//! Cleanup engine, read side (PLAN phase 7): resolves a `cleanup.toml` entry
//! to folders and tallies the files it would remove. Read-only and part of
//! every build; deletion lives in `apply::clean` (feature `apply`).
//!
//! Fixed rules (KNOWLEDGE_BASE §3.5): the location is checked again here,
//! only *content* is selected, reparse points are never followed, files
//! marked "system" are left alone and nothing is selected while one of the
//! entry's owner processes runs.

use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use pcu_core::SysError;
use pcu_core::cleanup::{CleanupSpec, KnownFolder, Tally, check_location};
use pcu_core::kb::CleanupEntry;
use windows::Win32::UI::Shell::{
    FOLDERID_LocalAppData, FOLDERID_ProgramData, FOLDERID_RoamingAppData, FOLDERID_Windows,
};

use crate::process::ProcessReader;
use crate::startup::known_folder;

const ATTR_SYSTEM: u32 = 0x4;
const ATTR_REPARSE_POINT: u32 = 0x400;
/// Deeper trees are not followed (no legitimate cache nests this deep).
const MAX_DEPTH: usize = 32;

/// The knowledge-base entry for `id`, checked against the action's admin
/// flag and the fixed location rules.
pub(crate) fn entry(id: &str, admin: bool) -> Result<&'static CleanupEntry, SysError> {
    let e = pcu_knowledge::cleanup(id).ok_or(SysError::NotFound)?;
    if e.spec.needs_admin != admin {
        return Err(SysError::Invalid("cleanup admin flag does not match the entry"));
    }
    check_location(e.spec.folder, e.spec.subpath).map_err(SysError::Invalid)?;
    Ok(e)
}

fn root(folder: KnownFolder) -> Result<PathBuf, SysError> {
    let id = match folder {
        KnownFolder::LocalAppData => FOLDERID_LocalAppData,
        KnownFolder::RoamingAppData => FOLDERID_RoamingAppData,
        KnownFolder::ProgramData => FOLDERID_ProgramData,
        KnownFolder::Windows => FOLDERID_Windows,
    };
    known_folder(&id).ok_or(SysError::NotFound)
}

fn plain(attrs: u32) -> bool {
    attrs & ATTR_REPARSE_POINT == 0
}

/// Expands `subpath` under `base`: `*` matches every plain subfolder. Missing
/// folders and reparse points simply yield nothing.
pub(crate) fn expand(base: &Path, subpath: &str) -> Vec<PathBuf> {
    let mut current = vec![base.to_path_buf()];
    for seg in subpath.split('\\') {
        let mut next = Vec::new();
        for dir in &current {
            if seg == "*" {
                let Ok(rd) = std::fs::read_dir(dir) else { continue };
                for e in rd.flatten() {
                    if e.metadata().is_ok_and(|m| m.is_dir() && plain(m.file_attributes())) {
                        next.push(e.path());
                    }
                }
            } else {
                let p = dir.join(seg);
                if std::fs::symlink_metadata(&p).is_ok_and(|m| m.is_dir() && plain(m.file_attributes())) {
                    next.push(p);
                }
            }
        }
        current = next;
    }
    current
}

/// Calls `f` for every selected file in `folders`. A top folder that cannot be
/// listed is an error (so a preview never shows "nothing to clean" for a
/// location it could not read); unreadable subfolders are skipped.
pub(crate) fn visit(
    folders: &[PathBuf],
    spec: &CleanupSpec,
    now: SystemTime,
    f: &mut dyn FnMut(&Path, u64),
) -> Result<(), SysError> {
    for dir in folders {
        let rd = std::fs::read_dir(dir).map_err(|e| match e.kind() {
            std::io::ErrorKind::PermissionDenied => SysError::AccessDenied,
            _ => SysError::Other { code: e.raw_os_error().map_or(-1, i64::from), context: "read cleanup folder" },
        })?;
        walk(rd, spec, now, 0, f);
    }
    Ok(())
}

fn walk(rd: std::fs::ReadDir, spec: &CleanupSpec, now: SystemTime, depth: usize, f: &mut dyn FnMut(&Path, u64)) {
    for e in rd.flatten() {
        // `DirEntry::metadata` does not follow links on Windows.
        let Ok(m) = e.metadata() else { continue };
        let attrs = m.file_attributes();
        if !plain(attrs) {
            continue;
        }
        if m.is_dir() {
            if depth < MAX_DEPTH
                && let Ok(sub) = std::fs::read_dir(e.path())
            {
                walk(sub, spec, now, depth + 1, f);
            }
        } else if attrs & ATTR_SYSTEM == 0 {
            // A modification time in the future gives no age: the file is kept.
            let age = m.modified().ok().and_then(|t| now.duration_since(t).ok()).map(|d| d.as_secs());
            if spec.selects(&e.file_name().to_string_lossy(), age) {
                f(&e.path(), m.len());
            }
        }
    }
}

/// Lower-case image names of the running processes (one system call).
pub(crate) fn running_images() -> Result<Vec<String>, SysError> {
    Ok(ProcessReader::default().read_raw()?.into_iter().map(|p| p.name.to_lowercase()).collect())
}

/// Fails with [`SysError::InUse`] while an owner process runs.
pub(crate) fn check_owners(spec: &CleanupSpec) -> Result<(), SysError> {
    if spec.owner_processes.is_empty() {
        return Ok(());
    }
    let running = running_images()?;
    match spec.blocked_by(running.iter().map(String::as_str)) {
        Some(_) => Err(SysError::InUse),
        None => Ok(()),
    }
}

/// Resolved folders of an entry.
pub(crate) fn folders(spec: &CleanupSpec) -> Result<Vec<PathBuf>, SysError> {
    Ok(expand(&root(spec.folder)?, spec.subpath))
}

/// What cleaning `id` would remove right now.
pub(crate) fn tally(id: &str, admin: bool) -> Result<Tally, SysError> {
    let e = entry(id, admin)?;
    check_owners(&e.spec)?;
    let mut t = Tally::default();
    visit(&folders(&e.spec)?, &e.spec, SystemTime::now(), &mut |_, bytes| t.add(bytes))?;
    Ok(t)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use pcu_core::action::{Action, State};
    use pcu_core::batch::StateReader;

    use super::*;

    fn spec(min_age_hours: u32) -> CleanupSpec {
        CleanupSpec {
            folder: KnownFolder::LocalAppData,
            subpath: "x",
            include: &[],
            exclude: &["*.keep"],
            min_age_hours,
            owner_processes: &[],
            needs_admin: false,
            regenerates: true,
            permanent_allowed: false,
            kind: None,
        }
    }

    /// Ad hoc folder under the system temp dir, removed on drop (test only).
    struct TempTree(PathBuf);
    impl Drop for TempTree {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn tree() -> TempTree {
        let base = std::env::temp_dir().join(format!(
            "pcu-cleanup-test-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        for p in [r"Data\Profile 1\Cache\sub", r"Data\Default\Cache", r"Data\Other"] {
            std::fs::create_dir_all(base.join(p)).unwrap();
        }
        std::fs::write(base.join(r"Data\Profile 1\Cache\a.bin"), [0u8; 100]).unwrap();
        std::fs::write(base.join(r"Data\Profile 1\Cache\sub\b.bin"), [0u8; 50]).unwrap();
        std::fs::write(base.join(r"Data\Default\Cache\c.keep"), [0u8; 7]).unwrap();
        std::fs::write(base.join(r"Data\Other\d.bin"), [0u8; 9]).unwrap();
        TempTree(base)
    }

    #[test]
    fn expands_wildcards_and_tallies_only_selected_content() {
        let t = tree();
        let mut dirs = expand(&t.0, r"Data\*\Cache");
        dirs.sort();
        assert_eq!(dirs, [t.0.join(r"Data\Default\Cache"), t.0.join(r"Data\Profile 1\Cache")]);
        assert!(expand(&t.0, r"Data\Missing\Cache").is_empty());
        let mut tally = Tally::default();
        // As if a day had passed: everything is old enough.
        let later = SystemTime::now() + Duration::from_secs(2 * 86_400);
        visit(&dirs, &spec(24), later, &mut |_, b| tally.add(b)).unwrap();
        assert_eq!(tally, Tally { files: 2, bytes: 150 }, "the excluded file and the folder outside stay");
        // Fresh files are not selected.
        let mut fresh = Tally::default();
        visit(&dirs, &spec(24), SystemTime::now(), &mut |_, b| fresh.add(b)).unwrap();
        assert_eq!(fresh, Tally::default());
    }

    #[test]
    fn unknown_ids_and_wrong_admin_flags_are_refused() {
        assert_eq!(entry("no-such-entry", false).err(), Some(SysError::NotFound));
        assert!(matches!(entry("windows-temp", false), Err(SysError::Invalid(_))));
        assert!(entry("windows-temp", true).is_ok());
    }

    /// Live, read-only: the user's temp folder can be tallied without admin.
    #[test]
    fn reads_live_user_temp_tally() {
        let a = Action::CleanFolder { id: "user-temp".into(), admin: false, permanent: false };
        let s = crate::WindowsActionState.read_state(&a);
        assert!(matches!(s, Ok(State::Files { .. })), "{s:?}");
        assert!(!running_images().unwrap().is_empty());
    }
}
