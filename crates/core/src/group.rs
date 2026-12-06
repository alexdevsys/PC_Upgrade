//! Grouping of processes into applications (WINDOWS_APIS §2: process tree +
//! executable + publisher). Pure: no system calls.

use std::collections::HashMap;

use crate::perf::{PerfSample, ProcessStat};

/// Broad nature of a group, for sorting and wording in the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AppKind {
    App,
    /// One or more Windows services hosted in the same process(es).
    Service,
    /// Windows component without services (dwm.exe, explorer.exe, System...).
    Windows,
}

/// Aggregated view of the processes of one application.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AppGroup {
    /// Stable identity across samples (used by averages and UI selection).
    pub key: String,
    pub name: String,
    pub publisher: Option<String>,
    pub kind: Option<AppKind>,
    /// Image name of the root process, e.g. `chrome.exe`.
    pub image_name: String,
    pub pids: Vec<u32>,
    /// Display names of the hosted services (service groups only).
    pub services: Vec<String>,
    pub cpu_percent: f32,
    pub working_set: u64,
    pub private_working_set: u64,
    pub commit: u64,
    pub io_bytes_per_sec: f64,
    pub gpu_percent: Option<f32>,
}

impl AppGroup {
    pub fn kind(&self) -> AppKind {
        self.kind.unwrap_or(AppKind::App)
    }
}

/// Processes that belong to Windows even when their path cannot be read.
const WINDOWS_CORE: &[&str] = &[
    "csrss.exe",
    "lsass.exe",
    "memory compression",
    "registry",
    "secure system",
    "services.exe",
    "smss.exe",
    "system",
    "wininit.exe",
    "winlogon.exe",
];

#[derive(Debug, Clone)]
enum Own {
    /// Install directory (lower case) of an application.
    Dir(String),
    Service(String),
    Windows(String),
    /// Path unknown: grouped by image name.
    Image(String),
}

impl Own {
    fn key(&self) -> String {
        match self {
            Own::Dir(d) => format!("dir:{d}"),
            Own::Service(s) => format!("svc:{s}"),
            Own::Windows(n) => format!("win:{n}"),
            Own::Image(n) => format!("img:{n}"),
        }
    }
}

fn is_windows_path(lower_path: &str) -> bool {
    // `C:\Windows\...` on any drive letter.
    lower_path.get(1..).is_some_and(|rest| rest.starts_with(":\\windows\\"))
}

fn parent_dir(lower_path: &str) -> &str {
    lower_path.rfind('\\').map_or(lower_path, |i| &lower_path[..i])
}

/// Groups the processes of a sample. Result sorted by private working set, largest first.
pub fn group_processes(sample: &PerfSample) -> Vec<AppGroup> {
    let mut services_by_pid: HashMap<u32, Vec<&crate::perf::ServiceProcess>> = HashMap::new();
    for s in sample.services.iter() {
        services_by_pid.entry(s.pid).or_default().push(s);
    }
    let by_pid: HashMap<u32, &ProcessStat> = sample.processes.iter().map(|p| (p.pid, p)).collect();

    let own = |p: &ProcessStat| -> Own {
        let lower_name = p.name.to_ascii_lowercase();
        if let Some(svcs) = services_by_pid.get(&p.pid) {
            let mut names: Vec<String> = svcs.iter().map(|s| s.name.to_ascii_lowercase()).collect();
            names.sort();
            return Own::Service(names.join(","));
        }
        match &p.image {
            Some(img) => {
                let lower = img.path.to_ascii_lowercase();
                if is_windows_path(&lower) { Own::Windows(lower_name) } else { Own::Dir(parent_dir(&lower).to_owned()) }
            }
            None if WINDOWS_CORE.contains(&lower_name.as_str()) || p.pid == 4 => Own::Windows(lower_name),
            None => Own::Image(lower_name),
        }
    };
    let owns: HashMap<u32, Own> = sample.processes.iter().map(|p| (p.pid, own(p))).collect();

    // An application's helper in a sub-folder of its parent's folder, from the same
    // publisher, joins the parent's group (e.g. Steam\bin\cef\...\steamwebhelper.exe).
    let resolve = |pid: u32| -> String {
        let mut current = pid;
        let mut key = owns[&pid].key();
        for _ in 0..16 {
            let (Some(Own::Dir(dir)), Some(p)) = (owns.get(&current), by_pid.get(&current)) else { break };
            let parent = p.parent_pid;
            let (Some(Own::Dir(parent_dir)), Some(pp)) = (owns.get(&parent), by_pid.get(&parent)) else { break };
            let same_publisher = match (publisher(p), publisher(pp)) {
                (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
                _ => true,
            };
            let inside = dir == parent_dir || dir.starts_with(&format!("{parent_dir}\\"));
            if parent == current || !inside || !same_publisher {
                break;
            }
            key = owns[&parent].key();
            current = parent;
        }
        key
    };

    let mut groups: HashMap<String, AppGroup> = HashMap::new();
    for p in &sample.processes {
        if p.pid == 0 {
            continue; // System Idle Process: not an application.
        }
        let key = resolve(p.pid);
        let g = groups.entry(key.clone()).or_insert_with(|| {
            let kind = if key.starts_with("svc:") {
                AppKind::Service
            } else if key.starts_with("win:") {
                AppKind::Windows
            } else {
                AppKind::App
            };
            AppGroup { key, kind: Some(kind), ..Default::default() }
        });
        if let Some(svcs) = services_by_pid.get(&p.pid) {
            g.services.extend(svcs.iter().map(|s| s.display_name.clone()));
        }
        g.pids.push(p.pid);
        g.cpu_percent += p.cpu_percent;
        g.working_set += p.working_set;
        g.private_working_set += p.private_working_set;
        g.commit += p.commit;
        g.io_bytes_per_sec += p.io_bytes_per_sec;
        if let Some(gpu) = p.gpu_percent {
            g.gpu_percent = Some(g.gpu_percent.unwrap_or(0.0) + gpu);
        }
    }

    let mut out: Vec<AppGroup> = groups
        .into_values()
        .map(|mut g| {
            // The root (parent outside the group) names it; `pids` keeps sample order.
            let root = g
                .pids
                .iter()
                .find(|pid| by_pid.get(pid).is_some_and(|p| !g.pids.contains(&p.parent_pid)))
                .or(g.pids.first())
                .and_then(|pid| by_pid.get(pid));
            if let Some(r) = root {
                g.image_name = r.name.clone();
                g.name = display_name(r);
                g.publisher = publisher(r).map(str::to_owned);
            }
            if g.kind() == AppKind::Service {
                g.services.sort();
                g.services.dedup();
                if let Some(first) = g.services.first() {
                    g.name = if g.services.len() > 1 {
                        format!("{first} (+{})", g.services.len() - 1)
                    } else {
                        first.clone()
                    };
                }
            }
            g
        })
        .collect();
    out.sort_by(|a, b| b.private_working_set.cmp(&a.private_working_set).then_with(|| a.key.cmp(&b.key)));
    out
}

fn publisher(p: &ProcessStat) -> Option<&str> {
    p.image.as_ref().and_then(|i| i.publisher.as_deref()).filter(|s| !s.is_empty())
}

fn display_name(p: &ProcessStat) -> String {
    if let Some(d) = p.image.as_ref().and_then(|i| i.description.as_deref()).filter(|d| !d.trim().is_empty()) {
        return d.trim().to_owned();
    }
    p.name.strip_suffix(".exe").or_else(|| p.name.strip_suffix(".EXE")).unwrap_or(&p.name).to_owned()
}

/// Exponential moving average of each group's CPU use, so detectors react to
/// sustained load and not to a single busy second.
#[derive(Debug, Default)]
pub struct CpuAverager {
    ema: HashMap<String, f32>,
}

impl CpuAverager {
    const ALPHA: f32 = 0.2;

    pub fn new() -> Self {
        Self::default()
    }

    pub fn update(&mut self, groups: &[AppGroup]) {
        let mut next = HashMap::with_capacity(groups.len());
        for g in groups {
            let prev = self.ema.get(&g.key).copied().unwrap_or(g.cpu_percent);
            next.insert(g.key.clone(), prev + Self::ALPHA * (g.cpu_percent - prev));
        }
        self.ema = next;
    }

    pub fn get(&self, key: &str) -> Option<f32> {
        self.ema.get(key).copied()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::perf::{ImageInfo, ServiceProcess};

    fn p(pid: u32, parent: u32, name: &str, path: Option<&str>, publisher: Option<&str>) -> ProcessStat {
        ProcessStat {
            pid,
            parent_pid: parent,
            name: name.into(),
            image: path.map(|path| {
                Arc::new(ImageInfo { path: path.into(), description: None, publisher: publisher.map(Into::into) })
            }),
            private_working_set: 100,
            cpu_percent: 1.0,
            ..Default::default()
        }
    }

    fn sample(processes: Vec<ProcessStat>, services: Vec<ServiceProcess>) -> PerfSample {
        PerfSample { processes, services: Arc::new(services), ..Default::default() }
    }

    fn find(groups: &[AppGroup], pid: u32) -> &AppGroup {
        groups.iter().find(|g| g.pids.contains(&pid)).unwrap()
    }

    #[test]
    fn browser_processes_form_one_group() {
        let chrome = r"C:\Program Files\Google\Chrome\Application\chrome.exe";
        let g = group_processes(&sample(
            vec![
                p(100, 1, "chrome.exe", Some(chrome), Some("Google LLC")),
                p(101, 100, "chrome.exe", Some(chrome), Some("Google LLC")),
                p(102, 100, "chrome.exe", Some(chrome), Some("Google LLC")),
            ],
            vec![],
        ));
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].pids.len(), 3);
        assert_eq!(g[0].private_working_set, 300);
        assert!((g[0].cpu_percent - 3.0).abs() < 0.01);
        assert_eq!(g[0].name, "chrome");
    }

    #[test]
    fn helper_in_subfolder_joins_parent_only_with_same_publisher() {
        let g = group_processes(&sample(
            vec![
                p(10, 1, "steam.exe", Some(r"C:\Steam\steam.exe"), Some("Valve")),
                p(11, 10, "steamwebhelper.exe", Some(r"C:\Steam\bin\cef\steamwebhelper.exe"), Some("Valve")),
                p(12, 10, "game.exe", Some(r"C:\Steam\steamapps\common\Game\game.exe"), Some("Other Studio")),
            ],
            vec![],
        ));
        assert_eq!(find(&g, 11).key, find(&g, 10).key);
        assert_ne!(find(&g, 12).key, find(&g, 10).key);
    }

    #[test]
    fn svchost_is_named_after_its_services() {
        let host = r"C:\Windows\System32\svchost.exe";
        let g = group_processes(&sample(
            vec![p(500, 4, "svchost.exe", Some(host), Some("Microsoft")), p(501, 4, "svchost.exe", Some(host), None)],
            vec![
                ServiceProcess { pid: 500, name: "WSearch".into(), display_name: "Windows Search".into() },
                ServiceProcess { pid: 501, name: "SysMain".into(), display_name: "SysMain".into() },
            ],
        ));
        assert_eq!(g.len(), 2);
        assert_eq!(find(&g, 500).name, "Windows Search");
        assert_eq!(find(&g, 500).kind(), AppKind::Service);
    }

    #[test]
    fn windows_components_and_unreadable_core_processes() {
        let g = group_processes(&sample(
            vec![
                p(0, 0, "System Idle Process", None, None),
                p(4, 0, "System", None, None),
                p(800, 600, "dwm.exe", Some(r"C:\WINDOWS\system32\dwm.exe"), None),
                p(900, 4, "csrss.exe", None, None),
                p(901, 4, "mystery.exe", None, None),
            ],
            vec![],
        ));
        assert!(g.iter().all(|x| !x.pids.contains(&0)), "idle process is skipped");
        assert_eq!(find(&g, 800).kind(), AppKind::Windows);
        assert_eq!(find(&g, 900).kind(), AppKind::Windows);
        assert_eq!(find(&g, 4).kind(), AppKind::Windows);
        assert_eq!(find(&g, 901).kind(), AppKind::App);
    }

    #[test]
    fn parent_cycle_from_pid_reuse_terminates() {
        let g = group_processes(&sample(
            vec![p(1, 2, "a.exe", Some(r"C:\A\a.exe"), None), p(2, 1, "b.exe", Some(r"C:\A\b.exe"), None)],
            vec![],
        ));
        assert!(!g.is_empty());
    }

    #[test]
    fn averager_smooths_spikes() {
        let mut avg = CpuAverager::new();
        let mut g = AppGroup { key: "k".into(), cpu_percent: 0.0, ..Default::default() };
        avg.update(std::slice::from_ref(&g));
        g.cpu_percent = 100.0;
        avg.update(std::slice::from_ref(&g));
        let v = avg.get("k").unwrap();
        assert!(v > 0.0 && v < 50.0, "{v}");
    }
}
