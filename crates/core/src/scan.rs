//! Parallel directory scanner (ARCHITECTURE §4, WINDOWS_APIS §12).
//!
//! The backend only lists one directory at a time ([`DirLister`]); this module
//! owns the parallelism, cancellation, progress and the size tree, so the same
//! engine runs against the real disk and the simulated one.
//!
//! - N worker threads share a LIFO stack of directories (depth-first keeps the
//!   stack small and, on hard disks, reads stay close together).
//! - Reparse points (junctions, symlinks, cloud placeholders) are never followed.
//! - Hard links are counted once when the lister gives file ids.
//! - Memory: every directory is a node, but only the largest files of each
//!   directory are kept by name; the rest are summed. A global top-N is kept apart.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::SysError;
use crate::disk::{DirEntry, DirLister, MediaKind, Tag, classify, is_installer};

/// Logical size and size on disk.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Sizes {
    pub logical: u64,
    pub allocated: u64,
}

impl Sizes {
    fn add(&mut self, other: Sizes) {
        self.logical += other.logical;
        self.allocated += other.allocated;
    }

    /// The value that matters for ranking (`on_disk`: allocation, else logical).
    pub fn get(self, on_disk: bool) -> u64 {
        if on_disk { self.allocated } else { self.logical }
    }
}

#[derive(Debug, Clone)]
pub struct ScanOptions {
    pub threads: usize,
    /// Largest files kept by name per directory.
    pub files_per_dir: usize,
    /// Size of the global "largest files" list.
    pub top_files: usize,
}

impl ScanOptions {
    /// ARCHITECTURE §4: ≈ cores, at most 8; 2 on a hard disk (no seek thrashing).
    pub fn for_media(media: MediaKind, cpus: usize) -> Self {
        let threads = if media.is_rotational() { 2 } else { cpus.clamp(1, 8) };
        Self { threads, files_per_dir: 16, top_files: 100 }
    }
}

/// Shared between the scanning threads and the UI: counters and the cancel flag.
#[derive(Debug, Default)]
pub struct ScanProgress {
    dirs: AtomicU64,
    files: AtomicU64,
    bytes: AtomicU64,
    cancel: AtomicBool,
}

/// A copy of the counters for display.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProgressSnapshot {
    pub dirs: u64,
    pub files: u64,
    pub bytes: u64,
}

impl ScanProgress {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    pub fn snapshot(&self) -> ProgressSnapshot {
        ProgressSnapshot {
            dirs: self.dirs.load(Ordering::Relaxed),
            files: self.files.load(Ordering::Relaxed),
            bytes: self.bytes.load(Ordering::Relaxed),
        }
    }
}

/// Why a directory has no content in the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirStatus {
    Ok,
    /// Needs administrator (or another user's rights).
    Denied,
    /// Junction/symlink/placeholder: not followed on purpose.
    Reparse,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileItem {
    pub name: Box<str>,
    pub size: Sizes,
}

/// One directory of the scanned tree.
#[derive(Debug, Clone)]
pub struct DirNode {
    pub name: Box<str>,
    pub parent: Option<u32>,
    /// Subdirectories, largest (logical) first after the scan.
    pub children: Vec<u32>,
    /// Largest direct files, largest first.
    pub files: Vec<FileItem>,
    /// Direct files not kept in `files`.
    pub other_files: Sizes,
    pub other_count: u64,
    /// Sum of the direct files.
    pub own: Sizes,
    /// Whole subtree.
    pub total: Sizes,
    pub file_count: u64,
    pub dir_count: u64,
    pub status: DirStatus,
    pub tag: Option<Tag>,
    /// Installer files directly inside (only for `Tag::Downloads`).
    pub installers: Sizes,
}

impl DirNode {
    fn new(name: Box<str>, parent: Option<u32>, status: DirStatus) -> Self {
        Self {
            name,
            parent,
            children: Vec::new(),
            files: Vec::new(),
            other_files: Sizes::default(),
            other_count: 0,
            own: Sizes::default(),
            total: Sizes::default(),
            file_count: 0,
            dir_count: 0,
            status,
            tag: None,
            installers: Sizes::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopFile {
    pub dir: u32,
    pub name: Box<str>,
    pub size: Sizes,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScanStats {
    pub denied: u64,
    pub errors: u64,
    pub reparse_skipped: u64,
    /// Extra hard links of files already counted.
    pub hardlink_dupes: u64,
    pub threads: usize,
    pub elapsed: Duration,
    /// The lister reports real on-disk sizes.
    pub allocation_known: bool,
}

/// The finished tree. Node 0 is the scanned root.
#[derive(Debug, Clone)]
pub struct ScanResult {
    pub nodes: Vec<DirNode>,
    /// Largest files of the whole tree (by on-disk size, else logical), largest first.
    pub top_files: Vec<TopFile>,
    pub stats: ScanStats,
}

impl ScanResult {
    /// Absolute path of a node (`C:\Users\x`).
    pub fn path(&self, node: u32) -> String {
        let mut parts = Vec::new();
        let mut cur = Some(node);
        while let Some(i) = cur {
            let n = &self.nodes[i as usize];
            parts.push(&*n.name);
            cur = n.parent;
        }
        let mut out = String::new();
        for part in parts.iter().rev() {
            join_into(&mut out, part);
        }
        out
    }

    pub fn root(&self) -> &DirNode {
        &self.nodes[0]
    }
}

fn join_into(out: &mut String, name: &str) {
    if !out.is_empty() && !out.ends_with('\\') {
        out.push('\\');
    }
    out.push_str(name);
}

fn join(dir: &str, name: &str) -> String {
    let mut s = String::with_capacity(dir.len() + name.len() + 1);
    s.push_str(dir);
    join_into(&mut s, name);
    s
}

struct Job {
    node: u32,
    path: String,
    /// An ancestor is tagged: do not classify again (no nested proposals).
    tagged_above: bool,
}

struct Queue {
    jobs: Vec<Job>,
    active: usize,
}

const SHARDS: usize = 16;

struct Shared<'a> {
    lister: &'a dyn DirLister,
    opts: &'a ScanOptions,
    progress: &'a ScanProgress,
    queue: Mutex<Queue>,
    wake: Condvar,
    nodes: Mutex<Vec<DirNode>>,
    seen_ids: [Mutex<HashSet<u128>>; SHARDS],
    hardlink_dupes: AtomicU64,
}

/// Poisoning only means another worker panicked; the data is still consistent
/// enough to finish or cancel, and a panic propagates out of `thread::scope` anyway.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// (rank size, dir, name, logical, allocated).
type TopKey = (u64, u32, Box<str>, u64, u64);

/// Top-N by size with a min-heap.
#[derive(Default)]
struct TopN {
    heap: BinaryHeap<Reverse<TopKey>>,
}

impl TopN {
    fn offer(&mut self, cap: usize, dir: u32, name: &str, size: Sizes) {
        let key = size.allocated.max(size.logical);
        if cap == 0 {
            return;
        }
        if self.heap.len() < cap {
            self.heap.push(Reverse((key, dir, name.into(), size.logical, size.allocated)));
        } else if self.heap.peek().is_some_and(|Reverse(min)| key > min.0) {
            self.heap.pop();
            self.heap.push(Reverse((key, dir, name.into(), size.logical, size.allocated)));
        }
    }
}

/// Scans `root` (e.g. `C:\`) with the given lister. Blocks until done; run it on
/// a worker thread. Returns `Err(Cancelled)` if [`ScanProgress::cancel`] was called.
pub fn scan(
    lister: &dyn DirLister,
    root: &str,
    opts: &ScanOptions,
    progress: &ScanProgress,
) -> Result<ScanResult, SysError> {
    let started = Instant::now();
    let threads = opts.threads.max(1);
    let shared = Shared {
        lister,
        opts,
        progress,
        queue: Mutex::new(Queue { jobs: vec![Job { node: 0, path: root.to_owned(), tagged_above: false }], active: 0 }),
        wake: Condvar::new(),
        nodes: Mutex::new(vec![DirNode::new(root.into(), None, DirStatus::Ok)]),
        seen_ids: std::array::from_fn(|_| Mutex::new(HashSet::new())),
        hardlink_dupes: AtomicU64::new(0),
    };

    let tops: Vec<TopN> = std::thread::scope(|s| {
        let handles: Vec<_> = (0..threads).map(|_| s.spawn(|| worker(&shared))).collect();
        handles.into_iter().map(|h| h.join().unwrap_or_default()).collect()
    });
    if progress.is_cancelled() {
        return Err(SysError::Cancelled);
    }

    let mut nodes = shared.nodes.into_inner().unwrap_or_else(PoisonError::into_inner);
    // Children are always appended after their parent: a reverse pass sums subtrees.
    for i in (0..nodes.len()).rev() {
        let n = &mut nodes[i];
        n.total.add(n.own);
        n.file_count += n.files.len() as u64 + n.other_count;
        let (total, files, dirs, parent) = (n.total, n.file_count, n.dir_count, n.parent);
        if let Some(p) = parent {
            let p = &mut nodes[p as usize];
            p.total.add(total);
            p.file_count += files;
            p.dir_count += dirs + 1;
        }
    }
    let totals: Vec<u64> = nodes.iter().map(|n| n.total.logical).collect();
    for n in &mut nodes {
        n.children.sort_by_key(|&c| Reverse(totals[c as usize]));
    }

    let mut top: Vec<TopFile> = tops
        .into_iter()
        .flat_map(|t| t.heap.into_iter())
        .map(|Reverse((_, dir, name, logical, allocated))| TopFile { dir, name, size: Sizes { logical, allocated } })
        .collect();
    top.sort_by_key(|f| Reverse(f.size.allocated.max(f.size.logical)));
    top.truncate(opts.top_files);

    let mut stats = ScanStats {
        threads,
        elapsed: started.elapsed(),
        allocation_known: lister.reports_allocation(),
        hardlink_dupes: shared.hardlink_dupes.load(Ordering::Relaxed),
        ..ScanStats::default()
    };
    for n in &nodes {
        match n.status {
            DirStatus::Ok => {}
            DirStatus::Denied => stats.denied += 1,
            DirStatus::Reparse => stats.reparse_skipped += 1,
            DirStatus::Error => stats.errors += 1,
        }
    }
    Ok(ScanResult { nodes, top_files: top, stats })
}

fn next_job(shared: &Shared<'_>) -> Option<Job> {
    let mut q = lock(&shared.queue);
    loop {
        if shared.progress.is_cancelled() {
            shared.wake.notify_all();
            return None;
        }
        if let Some(job) = q.jobs.pop() {
            q.active += 1;
            return Some(job);
        }
        if q.active == 0 {
            // Nothing queued and nobody can queue more: done.
            shared.wake.notify_all();
            return None;
        }
        // Timed wait so a cancel is noticed even without a notification.
        q = shared.wake.wait_timeout(q, Duration::from_millis(50)).unwrap_or_else(PoisonError::into_inner).0;
    }
}

fn worker(shared: &Shared<'_>) -> TopN {
    let mut top = TopN::default();
    while let Some(job) = next_job(shared) {
        let new_jobs = process(shared, job, &mut top);
        let mut q = lock(&shared.queue);
        q.active -= 1;
        let any = !new_jobs.is_empty();
        q.jobs.extend(new_jobs);
        drop(q);
        if any {
            shared.wake.notify_all();
        } else {
            shared.wake.notify_one();
        }
    }
    top
}

fn process(shared: &Shared<'_>, job: Job, top: &mut TopN) -> Vec<Job> {
    let opts = shared.opts;
    let tag = if job.tagged_above { None } else { classify(&job.path) };
    let mut subdirs: Vec<(Box<str>, bool)> = Vec::new();
    let mut files: Vec<FileItem> = Vec::new();
    let mut own = Sizes::default();
    let mut count = 0u64;
    let mut installers = Sizes::default();

    let listed = shared.lister.list(&job.path, &mut |e: &DirEntry<'_>| {
        if e.is_dir {
            subdirs.push((e.name.into(), e.reparse));
            return;
        }
        let mut size = Sizes { logical: e.logical, allocated: e.allocated };
        if let Some(id) = e.file_id {
            let shard = (id as usize ^ (id >> 64) as usize) % SHARDS;
            if !lock(&shared.seen_ids[shard]).insert(id) {
                shared.hardlink_dupes.fetch_add(1, Ordering::Relaxed);
                size = Sizes::default();
            }
        }
        count += 1;
        own.add(size);
        if tag == Some(Tag::Downloads) && is_installer(e.name) {
            installers.add(size);
        }
        top.offer(opts.top_files, job.node, e.name, size);
        keep_largest(&mut files, opts.files_per_dir, e.name, size);
    });

    let status = match listed {
        Ok(()) => DirStatus::Ok,
        Err(SysError::AccessDenied) => DirStatus::Denied,
        Err(_) => DirStatus::Error,
    };
    shared.progress.dirs.fetch_add(1, Ordering::Relaxed);
    shared.progress.files.fetch_add(count, Ordering::Relaxed);
    shared.progress.bytes.fetch_add(own.logical, Ordering::Relaxed);

    let kept = files.iter().fold(Sizes::default(), |mut acc, f| {
        acc.add(f.size);
        acc
    });
    let other_count = count - files.len() as u64;
    let child_tagged = job.tagged_above || tag.is_some();

    let mut jobs = Vec::with_capacity(subdirs.len());
    let mut nodes = lock(&shared.nodes);
    let first = nodes.len() as u32;
    for (offset, (name, reparse)) in subdirs.into_iter().enumerate() {
        let idx = first + offset as u32;
        let status = if reparse { DirStatus::Reparse } else { DirStatus::Ok };
        if !reparse {
            jobs.push(Job { node: idx, path: join(&job.path, &name), tagged_above: child_tagged });
        }
        nodes.push(DirNode::new(name, Some(job.node), status));
    }
    let end = nodes.len() as u32;
    let n = &mut nodes[job.node as usize];
    n.children.extend(first..end);
    n.status = status;
    n.tag = tag;
    n.own = own;
    n.other_files = Sizes { logical: own.logical - kept.logical, allocated: own.allocated - kept.allocated };
    n.other_count = other_count;
    n.files = files;
    n.installers = installers;
    // `file_count` is finished in the post-pass (it adds `files.len() + other_count`).
    drop(nodes);
    jobs
}

/// Keeps `files` as the `cap` largest (logical), largest first.
fn keep_largest(files: &mut Vec<FileItem>, cap: usize, name: &str, size: Sizes) {
    if cap == 0 {
        return;
    }
    if files.len() == cap {
        if files.last().is_some_and(|f| f.size.logical >= size.logical) {
            return;
        }
        files.pop();
    }
    let pos = files.partition_point(|f| f.size.logical >= size.logical);
    files.insert(pos, FileItem { name: name.into(), size });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::CleanupKind;
    use std::collections::HashMap;

    /// (name, is_dir, size, reparse, file id).
    type MemEntry = (String, bool, u64, bool, Option<u128>);

    /// Minimal in-memory tree: path → entries.
    #[derive(Default)]
    struct MemFs {
        dirs: HashMap<String, Vec<MemEntry>>,
        denied: Vec<String>,
    }

    impl MemFs {
        fn dir(&mut self, path: &str) -> &mut Vec<MemEntry> {
            self.dirs.entry(path.to_lowercase()).or_default()
        }
    }

    impl DirLister for MemFs {
        fn list(&self, path: &str, visit: &mut dyn FnMut(&DirEntry<'_>)) -> Result<(), SysError> {
            if self.denied.iter().any(|d| d.eq_ignore_ascii_case(path)) {
                return Err(SysError::AccessDenied);
            }
            let entries = self.dirs.get(&path.to_lowercase()).ok_or(SysError::NotFound)?;
            for (name, is_dir, size, reparse, id) in entries {
                visit(&DirEntry {
                    name,
                    is_dir: *is_dir,
                    logical: *size,
                    allocated: size.div_ceil(4096) * 4096,
                    reparse: *reparse,
                    file_id: *id,
                });
            }
            Ok(())
        }

        fn reports_allocation(&self) -> bool {
            true
        }
    }

    fn sample_fs() -> MemFs {
        let mut fs = MemFs::default();
        fs.dir(r"C:\").extend([
            ("Users".into(), true, 0, false, None),
            ("Windows".into(), true, 0, false, None),
            ("Link".into(), true, 0, true, None),
            ("System Volume Information".into(), true, 0, false, None),
            ("pagefile.sys".into(), false, 8000, false, Some(1)),
        ]);
        fs.dir(r"C:\Users").push(("ana".into(), true, 0, false, None));
        fs.dir(r"C:\Users\ana")
            .extend([("AppData".into(), true, 0, false, None), ("Downloads".into(), true, 0, false, None)]);
        fs.dir(r"C:\Users\ana\AppData").push(("Local".into(), true, 0, false, None));
        fs.dir(r"C:\Users\ana\AppData\Local").push(("Temp".into(), true, 0, false, None));
        fs.dir(r"C:\Users\ana\AppData\Local\Temp")
            .extend([("a.tmp".into(), false, 100, false, Some(10)), ("Temp".into(), true, 0, false, None)]);
        fs.dir(r"C:\Users\ana\AppData\Local\Temp\Temp").push(("b.tmp".into(), false, 50, false, Some(11)));
        fs.dir(r"C:\Users\ana\Downloads").extend([
            ("setup.exe".into(), false, 3000, false, Some(20)),
            ("photo.jpg".into(), false, 500, false, Some(21)),
        ]);
        fs.dir(r"C:\Windows")
            .extend([("System32".into(), true, 0, false, None), ("WinSxS".into(), true, 0, false, None)]);
        // The same file (id 30) hard-linked in two folders.
        fs.dir(r"C:\Windows\System32").push(("kernel.dll".into(), false, 2000, false, Some(30)));
        fs.dir(r"C:\Windows\WinSxS").push(("kernel.dll".into(), false, 2000, false, Some(30)));
        fs.denied.push(r"C:\System Volume Information".into());
        fs
    }

    fn opts(threads: usize) -> ScanOptions {
        ScanOptions { threads, files_per_dir: 1, top_files: 3 }
    }

    #[test]
    fn totals_hardlinks_reparse_and_denied() {
        let fs = sample_fs();
        for threads in [1, 4] {
            let progress = ScanProgress::default();
            let r = scan(&fs, r"C:\", &opts(threads), &progress).unwrap();
            // 8000 + 100 + 50 + 3000 + 500 + 2000 (kernel.dll once).
            assert_eq!(r.root().total.logical, 13_650, "threads={threads}");
            assert_eq!(r.root().file_count, 7);
            assert_eq!(r.stats.hardlink_dupes, 1);
            assert_eq!(r.stats.reparse_skipped, 1);
            assert_eq!(r.stats.denied, 1);
            assert_eq!(progress.snapshot().files, 7);
            // Children sorted largest first: pagefile is a file, so Users (3650) > Windows (2000).
            let first = &r.nodes[r.root().children[0] as usize];
            assert_eq!(&*first.name, "Users");
            // Allocation rounds each file up to 4 KiB.
            assert!(r.root().total.allocated > r.root().total.logical);
        }
    }

    #[test]
    fn paths_tags_and_proposals() {
        let fs = sample_fs();
        let r = scan(&fs, r"C:\", &opts(2), &ScanProgress::default()).unwrap();
        let temp = r.nodes.iter().position(|n| n.tag == Some(Tag::Cleanup(CleanupKind::UserTemp))).unwrap() as u32;
        assert_eq!(r.path(temp), r"C:\Users\ana\AppData\Local\Temp");
        // The nested Temp\Temp is inside the proposal, not a second one.
        let props = crate::disk::proposals(&r);
        assert_eq!(props.iter().filter(|p| p.kind == CleanupKind::UserTemp).count(), 1);
        let temp_prop = props.iter().find(|p| p.kind == CleanupKind::UserTemp).unwrap();
        assert_eq!(temp_prop.size.logical, 150);
        let inst = props.iter().find(|p| p.kind == CleanupKind::Installers).unwrap();
        assert_eq!(inst.size.logical, 3000);
    }

    #[test]
    fn largest_files_are_kept_and_the_rest_summed() {
        let fs = sample_fs();
        let r = scan(&fs, r"C:\", &opts(1), &ScanProgress::default()).unwrap();
        let dl = r.nodes.iter().find(|n| &*n.name == "Downloads").unwrap();
        assert_eq!(dl.files.len(), 1);
        assert_eq!(&*dl.files[0].name, "setup.exe");
        assert_eq!(dl.other_count, 1);
        assert_eq!(dl.other_files.logical, 500);
        assert_eq!(r.top_files.len(), 3);
        assert_eq!(&*r.top_files[0].name, "pagefile.sys");
        assert_eq!(r.path(r.top_files[0].dir), r"C:\");
    }

    #[test]
    fn cancelled_scan_reports_cancelled() {
        let fs = sample_fs();
        let progress = ScanProgress::default();
        progress.cancel();
        assert_eq!(scan(&fs, r"C:\", &opts(4), &progress).unwrap_err(), SysError::Cancelled);
    }

    #[test]
    fn hdd_uses_fewer_threads() {
        assert_eq!(ScanOptions::for_media(MediaKind::Hdd, 16).threads, 2);
        assert_eq!(ScanOptions::for_media(MediaKind::NvmeSsd, 16).threads, 8);
        assert_eq!(ScanOptions::for_media(MediaKind::NvmeSsd, 0).threads, 1);
    }
}
