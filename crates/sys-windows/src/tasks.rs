//! Scheduled tasks through the Task Scheduler COM API (WINDOWS_APIS §9).
//! Read-only: only getters are called; folders that deny reading without
//! administrator rights are counted, not reported as errors.

use pcu_core::SysError;
use pcu_core::inventory::{Listing, ScheduledTask, TaskState, TriggerKind};
use windows::Win32::Foundation::{E_ACCESSDENIED, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, VARIANT_BOOL};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::TaskScheduler::{
    IExecAction, IRegisteredTask, ITaskFolder, ITaskService, TASK_ACTION_EXEC, TASK_ACTION_TYPE, TASK_ENUM_HIDDEN,
    TASK_RUNLEVEL_HIGHEST, TASK_RUNLEVEL_TYPE, TASK_STATE_DISABLED, TASK_STATE_QUEUED, TASK_STATE_READY,
    TASK_STATE_RUNNING, TASK_TRIGGER_BOOT, TASK_TRIGGER_EVENT, TASK_TRIGGER_IDLE, TASK_TRIGGER_LOGON,
    TASK_TRIGGER_REGISTRATION, TASK_TRIGGER_SESSION_STATE_CHANGE, TASK_TRIGGER_TIME, TASK_TRIGGER_TYPE2, TaskScheduler,
};
use windows::Win32::System::Variant::VARIANT;
use windows::core::{BSTR, Interface};

use crate::com::ComApartment;

/// Deepest folder level walked (the real tree is 4-5 levels deep).
const MAX_DEPTH: u32 = 16;

fn text(b: &BSTR) -> String {
    String::from_utf16_lossy(b)
}

pub(crate) fn com_err(e: &windows::core::Error, context: &'static str) -> SysError {
    if e.code() == E_ACCESSDENIED {
        SysError::AccessDenied
    } else {
        SysError::Other { code: i64::from(e.code().0), context }
    }
}

pub(crate) fn scheduled_tasks() -> Result<Listing<ScheduledTask>, SysError> {
    let com = ComApartment::init();
    if !com.is_ok() {
        return Err(SysError::Other { code: 0, context: "CoInitializeEx" });
    }
    // SAFETY: COM is initialised; the service is released by Drop.
    let service: ITaskService = unsafe { CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER) }
        .map_err(|e| com_err(&e, "TaskScheduler"))?;
    let empty = VARIANT::default();
    // SAFETY: empty VARIANTs = local machine, current user.
    unsafe { service.Connect(&empty, &empty, &empty, &empty) }.map_err(|e| com_err(&e, "ITaskService::Connect"))?;
    // SAFETY: valid, connected service.
    let root = unsafe { service.GetFolder(&BSTR::from("\\")) }.map_err(|e| com_err(&e, "GetFolder"))?;
    let mut list = Listing::default();
    walk(&root, 0, &mut list);
    list.items.sort_by_key(|t| t.path.to_lowercase());
    Ok(list)
}

/// The Task Scheduler root folder with the COM apartment it lives in.
/// Fields drop in order: the folder is released before COM is uninitialised.
pub(crate) struct TaskRoot {
    pub(crate) root: ITaskFolder,
    _com: ComApartment,
}

pub(crate) fn connect() -> Result<TaskRoot, SysError> {
    let com = ComApartment::init();
    if !com.is_ok() {
        return Err(SysError::Other { code: 0, context: "CoInitializeEx" });
    }
    // SAFETY: COM is initialised; interfaces are released by Drop.
    let service: ITaskService = unsafe { CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER) }
        .map_err(|e| com_err(&e, "TaskScheduler"))?;
    let empty = VARIANT::default();
    // SAFETY: empty VARIANTs = local machine, current user.
    unsafe { service.Connect(&empty, &empty, &empty, &empty) }.map_err(|e| com_err(&e, "ITaskService::Connect"))?;
    // SAFETY: valid, connected service.
    let root = unsafe { service.GetFolder(&BSTR::from("\\")) }.map_err(|e| com_err(&e, "GetFolder"))?;
    Ok(TaskRoot { root, _com: com })
}

impl TaskRoot {
    pub(crate) fn task(&self, path: &str) -> Result<IRegisteredTask, SysError> {
        // SAFETY: valid folder; the path is passed as an owned BSTR.
        unsafe { self.root.GetTask(&BSTR::from(path)) }.map_err(|e| {
            if e.code() == ERROR_FILE_NOT_FOUND.to_hresult() || e.code() == ERROR_PATH_NOT_FOUND.to_hresult() {
                SysError::NotFound
            } else {
                com_err(&e, "ITaskFolder::GetTask")
            }
        })
    }
}

/// Whether one task is enabled (preview and prior state of an action).
pub(crate) fn task_enabled(path: &str) -> Result<bool, SysError> {
    let root = connect()?;
    let task = root.task(path)?;
    // SAFETY: getter on a valid registered task.
    unsafe { task.Enabled() }.map(|b| b.as_bool()).map_err(|e| com_err(&e, "IRegisteredTask::Enabled"))
}

fn walk(folder: &ITaskFolder, depth: u32, list: &mut Listing<ScheduledTask>) {
    // SAFETY: getters on a valid folder; every interface is released by Drop.
    unsafe {
        match folder.GetTasks(TASK_ENUM_HIDDEN.0) {
            Ok(tasks) => {
                let n = tasks.Count().unwrap_or(0);
                for i in 1..=n {
                    if let Ok(task) = tasks.get_Item(&VARIANT::from(i))
                        && let Some(t) = read_task(&task)
                    {
                        list.items.push(t);
                    }
                }
            }
            Err(_) => list.inaccessible += 1,
        }
        if depth >= MAX_DEPTH {
            return;
        }
        let Ok(subs) = folder.GetFolders(0) else {
            list.inaccessible += 1;
            return;
        };
        let n = subs.Count().unwrap_or(0);
        for i in 1..=n {
            if let Ok(sub) = subs.get_Item(&VARIANT::from(i)) {
                walk(&sub, depth + 1, list);
            }
        }
    }
}

/// OLE automation date (days since 1899-12-30) → Unix seconds. Values before
/// 2000 mean "never" (the API returns 1899/1999 placeholders).
fn ole_date(d: f64) -> Option<i64> {
    const UNIX_EPOCH_OLE: f64 = 25_569.0;
    const YEAR_2000_OLE: f64 = 36_526.0;
    (d >= YEAR_2000_OLE).then_some(((d - UNIX_EPOCH_OLE) * 86_400.0) as i64)
}

fn read_task(task: &IRegisteredTask) -> Option<ScheduledTask> {
    // SAFETY: getters on a valid registered task; out pointers are valid locals.
    unsafe {
        let path = text(&task.Path().ok()?);
        let state = match task.State().unwrap_or_default() {
            s if s == TASK_STATE_DISABLED => TaskState::Disabled,
            s if s == TASK_STATE_QUEUED => TaskState::Queued,
            s if s == TASK_STATE_READY => TaskState::Ready,
            s if s == TASK_STATE_RUNNING => TaskState::Running,
            _ => TaskState::Unknown,
        };
        let mut t = ScheduledTask {
            path,
            enabled: task.Enabled().is_ok_and(|b| b.as_bool()),
            state,
            hidden: false,
            author: String::new(),
            actions: Vec::new(),
            triggers: Vec::new(),
            elevated: false,
            user: String::new(),
            last_run: task.LastRunTime().ok().and_then(ole_date),
            next_run: task.NextRunTime().ok().and_then(ole_date),
        };
        // The definition may be unreadable for some system tasks: keep the basics.
        let Ok(def) = task.Definition() else { return Some(t) };
        if let Ok(info) = def.RegistrationInfo() {
            let mut author = BSTR::new();
            if info.Author(&mut author).is_ok() {
                t.author = crate::services::resolve_indirect(&text(&author));
            }
        }
        if let Ok(settings) = def.Settings() {
            let mut hidden = VARIANT_BOOL::default();
            if settings.Hidden(&mut hidden).is_ok() {
                t.hidden = hidden.as_bool();
            }
        }
        if let Ok(p) = def.Principal() {
            let mut level = TASK_RUNLEVEL_TYPE::default();
            t.elevated = p.RunLevel(&mut level).is_ok() && level == TASK_RUNLEVEL_HIGHEST;
            let (mut user, mut group) = (BSTR::new(), BSTR::new());
            let _ = p.UserId(&mut user);
            let _ = p.GroupId(&mut group);
            t.user = if user.is_empty() { text(&group) } else { text(&user) };
        }
        if let Ok(actions) = def.Actions() {
            let mut n = 0i32;
            let _ = actions.Count(&mut n);
            for i in 1..=n {
                let Ok(a) = actions.get_Item(i) else { continue };
                let mut kind = TASK_ACTION_TYPE::default();
                let _ = a.Type(&mut kind);
                if kind != TASK_ACTION_EXEC {
                    // COM handler, e-mail or message actions: no command line to show.
                    t.actions.push(String::from("(COM)"));
                    continue;
                }
                let Ok(exec) = a.cast::<IExecAction>() else { continue };
                let (mut p, mut args) = (BSTR::new(), BSTR::new());
                let _ = exec.Path(&mut p);
                let _ = exec.Arguments(&mut args);
                t.actions.push(if args.is_empty() { text(&p) } else { format!("{} {}", text(&p), text(&args)) });
            }
        }
        if let Ok(triggers) = def.Triggers() {
            let mut n = 0i32;
            let _ = triggers.Count(&mut n);
            for i in 1..=n {
                let Ok(tr) = triggers.get_Item(i) else { continue };
                let mut kind = TASK_TRIGGER_TYPE2::default();
                let _ = tr.Type(&mut kind);
                t.triggers.push(match kind {
                    k if k == TASK_TRIGGER_BOOT => TriggerKind::Boot,
                    k if k == TASK_TRIGGER_LOGON => TriggerKind::Logon,
                    k if k == TASK_TRIGGER_IDLE => TriggerKind::Idle,
                    k if k == TASK_TRIGGER_EVENT => TriggerKind::Event,
                    k if k == TASK_TRIGGER_SESSION_STATE_CHANGE => TriggerKind::SessionChange,
                    k if k == TASK_TRIGGER_REGISTRATION => TriggerKind::Registration,
                    k if k == TASK_TRIGGER_TIME || (2..=5).contains(&k.0) => TriggerKind::Time,
                    _ => TriggerKind::Other,
                });
            }
        }
        Some(t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ole_dates() {
        assert_eq!(ole_date(0.0), None);
        assert_eq!(ole_date(25_569.0 + 11_000.0), Some(11_000 * 86_400));
    }

    /// Live, read-only: every Windows install has dozens of Microsoft tasks.
    #[test]
    fn lists_microsoft_tasks() {
        let list = scheduled_tasks().expect("tasks");
        assert!(list.items.len() > 20, "{} tasks", list.items.len());
        assert!(list.items.iter().any(|t| t.is_microsoft() && !t.triggers.is_empty()));
    }
}
