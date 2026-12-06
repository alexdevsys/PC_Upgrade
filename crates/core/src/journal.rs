//! Change journal (SAFETY §3.6, ARCHITECTURE §6).
//!
//! JSON Lines, one file per month (`YYYY-MM.jsonl`) in
//! `%LOCALAPPDATA%\PC_Upgrade\journal\`. Each change is written twice: the
//! *intent* (with the prior state) before touching the system and the
//! *result* after, so a batch cut short by a crash or power loss is visible
//! and can still be reverted. Lines that do not parse are skipped and counted,
//! never fatal. The demo uses an in-memory journal: it writes no files.

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use serde::{Deserialize, Serialize};

use crate::SysError;
use crate::action::{Action, State};
use crate::time::civil;

/// Outcome of the restore point requested before a batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RestorePoint {
    Created,
    /// System Protection is off on the system drive: the batch went ahead with a warning.
    ProtectionDisabled,
}

/// One journal line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Record {
    BatchStart {
        batch: String,
        at: i64,
        description: String,
        actions: u32,
    },
    RestorePoint {
        batch: String,
        at: i64,
        outcome: Result<RestorePoint, String>,
    },
    /// Written before the change: if no `Applied` follows, the batch was interrupted.
    Intent {
        batch: String,
        seq: u32,
        at: i64,
        action: Action,
        prior: State,
    },
    Applied {
        batch: String,
        seq: u32,
        at: i64,
        error: Option<String>,
        /// State read after a change the app cannot revert (cleanup).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<State>,
    },
    Reverted {
        batch: String,
        seq: u32,
        at: i64,
        error: Option<String>,
    },
    BatchEnd {
        batch: String,
        at: i64,
        aborted: bool,
    },
}

impl Record {
    fn at(&self) -> i64 {
        match self {
            Self::BatchStart { at, .. }
            | Self::RestorePoint { at, .. }
            | Self::Intent { at, .. }
            | Self::Applied { at, .. }
            | Self::Reverted { at, .. }
            | Self::BatchEnd { at, .. } => *at,
        }
    }
}

#[derive(Debug, Clone)]
enum Store {
    Dir(PathBuf),
    Memory(Arc<Mutex<Vec<String>>>),
}

/// Where journal lines go. Cheap to clone; clones share the same storage.
#[derive(Debug, Clone)]
pub struct Journal {
    store: Store,
}

fn io_err(e: &std::io::Error, context: &'static str) -> SysError {
    match e.kind() {
        std::io::ErrorKind::PermissionDenied => SysError::AccessDenied,
        _ => SysError::Other { code: e.raw_os_error().map_or(-1, i64::from), context },
    }
}

impl Journal {
    /// A journal stored in `dir` (created on first write, never on read).
    pub fn in_dir(dir: impl Into<PathBuf>) -> Self {
        Self { store: Store::Dir(dir.into()) }
    }

    /// A journal kept in memory (demo mode and tests).
    pub fn in_memory() -> Self {
        Self { store: Store::Memory(Arc::default()) }
    }

    /// Appends one record and makes it durable before returning.
    pub fn append(&self, record: &Record) -> Result<(), SysError> {
        let mut line = serde_json::to_string(record).map_err(|_| SysError::Invalid("journal record"))?;
        match &self.store {
            Store::Memory(lines) => {
                lines.lock().unwrap_or_else(PoisonError::into_inner).push(line);
                Ok(())
            }
            Store::Dir(dir) => {
                fs::create_dir_all(dir).map_err(|e| io_err(&e, "create journal folder"))?;
                let (y, m, ..) = civil(record.at());
                let path = dir.join(format!("{y:04}-{m:02}.jsonl"));
                let mut file =
                    OpenOptions::new().create(true).append(true).open(&path).map_err(|e| io_err(&e, "open journal"))?;
                line.push('\n');
                file.write_all(line.as_bytes()).map_err(|e| io_err(&e, "write journal"))?;
                file.sync_data().map_err(|e| io_err(&e, "flush journal"))
            }
        }
    }

    fn lines(&self) -> Result<Vec<String>, SysError> {
        match &self.store {
            Store::Memory(lines) => Ok(lines.lock().unwrap_or_else(PoisonError::into_inner).clone()),
            Store::Dir(dir) => {
                let entries = match fs::read_dir(dir) {
                    Ok(e) => e,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
                    Err(e) => return Err(io_err(&e, "read journal folder")),
                };
                let mut files: Vec<PathBuf> = entries
                    .filter_map(Result::ok)
                    .map(|e| e.path())
                    .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("jsonl")))
                    .collect();
                // `YYYY-MM` names sort chronologically.
                files.sort();
                let mut out = Vec::new();
                for f in files {
                    let text = fs::read_to_string(&f).map_err(|e| io_err(&e, "read journal"))?;
                    out.extend(text.lines().map(str::to_owned));
                }
                Ok(out)
            }
        }
    }

    /// Reads every batch, newest first.
    pub fn load(&self) -> Result<History, SysError> {
        let mut skipped = 0;
        let records: Vec<Record> = self
            .lines()?
            .iter()
            .filter(|l| !l.trim().is_empty())
            .filter_map(|l| {
                let r = serde_json::from_str(l).ok();
                skipped += usize::from(r.is_none());
                r
            })
            .collect();
        Ok(History::from_records(records, skipped))
    }
}

/// One change inside a journaled batch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepRecord {
    pub seq: u32,
    pub action: Action,
    pub prior: State,
    /// `None`: the intent was written but no result (interrupted).
    pub applied: Option<Result<(), String>>,
    /// State read after a change the app cannot revert (cleanup).
    pub after: Option<State>,
    pub reverted: Option<Result<(), String>>,
}

impl StepRecord {
    /// May have changed the system and has not been successfully reverted.
    /// Interrupted steps count: the revert itself checks the current state.
    pub fn revertible(&self) -> bool {
        self.action.revertible() && !matches!(self.applied, Some(Err(_))) && !matches!(self.reverted, Some(Ok(())))
    }

    pub fn interrupted(&self) -> bool {
        self.applied.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchRecord {
    pub id: String,
    pub started: i64,
    pub description: String,
    pub restore_point: Option<Result<RestorePoint, String>>,
    pub steps: Vec<StepRecord>,
    /// `None` if the batch never wrote its end record.
    pub aborted: Option<bool>,
}

impl BatchRecord {
    /// Cut short by a crash: no end record, or a change without result.
    pub fn interrupted(&self) -> bool {
        self.aborted.is_none() || self.steps.iter().any(StepRecord::interrupted)
    }

    pub fn revertible_steps(&self) -> impl Iterator<Item = &StepRecord> {
        self.steps.iter().filter(|s| s.revertible())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct History {
    /// Newest first.
    pub batches: Vec<BatchRecord>,
    /// Lines that could not be read (corrupt or from a newer version).
    pub skipped_lines: usize,
}

impl History {
    fn from_records(records: Vec<Record>, mut skipped: usize) -> Self {
        let mut order: Vec<String> = Vec::new();
        let mut batches: HashMap<String, BatchRecord> = HashMap::new();
        for r in records {
            match r {
                Record::BatchStart { batch, at, description, .. } => {
                    order.push(batch.clone());
                    batches.insert(
                        batch.clone(),
                        BatchRecord {
                            id: batch,
                            started: at,
                            description,
                            restore_point: None,
                            steps: Vec::new(),
                            aborted: None,
                        },
                    );
                }
                other => {
                    let ok = apply_record(&mut batches, other);
                    skipped += usize::from(!ok);
                }
            }
        }
        let mut list: Vec<BatchRecord> = order.into_iter().filter_map(|id| batches.remove(&id)).collect();
        list.reverse();
        Self { batches: list, skipped_lines: skipped }
    }
}

/// Folds a non-start record into its batch. `false` if it refers to nothing known.
fn apply_record(batches: &mut HashMap<String, BatchRecord>, r: Record) -> bool {
    let to_result = |e: Option<String>| e.map_or(Ok(()), Err);
    match r {
        Record::BatchStart { .. } => false,
        Record::RestorePoint { batch, outcome, .. } => {
            batches.get_mut(&batch).map(|b| b.restore_point = Some(outcome)).is_some()
        }
        Record::Intent { batch, seq, action, prior, .. } => batches
            .get_mut(&batch)
            .map(|b| b.steps.push(StepRecord { seq, action, prior, applied: None, after: None, reverted: None }))
            .is_some(),
        Record::Applied { batch, seq, error, after, .. } => step(batches, &batch, seq)
            .map(|s| {
                s.applied = Some(to_result(error));
                s.after = after;
            })
            .is_some(),
        Record::Reverted { batch, seq, error, .. } => {
            step(batches, &batch, seq).map(|s| s.reverted = Some(to_result(error))).is_some()
        }
        Record::BatchEnd { batch, aborted, .. } => batches.get_mut(&batch).map(|b| b.aborted = Some(aborted)).is_some(),
    }
}

fn step<'a>(batches: &'a mut HashMap<String, BatchRecord>, batch: &str, seq: u32) -> Option<&'a mut StepRecord> {
    batches.get_mut(batch)?.steps.iter_mut().find(|s| s.seq == seq)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::action::ServiceStart;

    fn intent(batch: &str, seq: u32) -> Record {
        Record::Intent {
            batch: batch.into(),
            seq,
            at: 1_796_579_046,
            action: Action::SetServiceStart { service: "SysMain".into(), to: ServiceStart::Disabled },
            prior: State::ServiceStart(ServiceStart::Auto),
        }
    }

    fn start(batch: &str, at: i64) -> Record {
        Record::BatchStart { batch: batch.into(), at, description: "test".into(), actions: 1 }
    }

    #[test]
    fn rebuilds_batches_and_detects_interruptions() {
        let j = Journal::in_memory();
        j.append(&start("a", 1)).unwrap();
        j.append(&intent("a", 0)).unwrap();
        j.append(&Record::Applied { batch: "a".into(), seq: 0, at: 2, error: None, after: None }).unwrap();
        j.append(&Record::BatchEnd { batch: "a".into(), at: 3, aborted: false }).unwrap();
        j.append(&start("b", 10)).unwrap();
        j.append(&intent("b", 0)).unwrap(); // crash here
        let h = j.load().unwrap();
        assert_eq!(h.batches.len(), 2);
        assert_eq!(h.batches[0].id, "b", "newest first");
        assert!(h.batches[0].interrupted());
        assert!(h.batches[0].steps[0].revertible());
        assert!(!h.batches[1].interrupted());
        assert_eq!(h.batches[1].steps[0].applied, Some(Ok(())));
    }

    #[test]
    fn reverted_and_failed_steps_are_not_revertible() {
        let j = Journal::in_memory();
        j.append(&start("a", 1)).unwrap();
        j.append(&intent("a", 0)).unwrap();
        j.append(&Record::Applied { batch: "a".into(), seq: 0, at: 2, error: Some("denied".into()), after: None })
            .unwrap();
        j.append(&intent("a", 1)).unwrap();
        j.append(&Record::Applied { batch: "a".into(), seq: 1, at: 2, error: None, after: None }).unwrap();
        j.append(&Record::Reverted { batch: "a".into(), seq: 1, at: 5, error: None }).unwrap();
        let b = &j.load().unwrap().batches[0];
        assert_eq!(b.revertible_steps().count(), 0);
    }

    #[test]
    fn files_are_monthly_and_corrupt_lines_are_skipped() {
        let dir = std::env::temp_dir().join(format!("pcu-journal-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let j = Journal::in_dir(&dir);
        assert_eq!(j.load().unwrap(), History::default(), "missing folder = empty history");
        assert!(!dir.exists(), "reading never creates the folder");
        j.append(&start("old", 1_793_318_400)).unwrap(); // 2026-10-31
        j.append(&start("new", 1_796_579_046)).unwrap(); // 2026-12-06
        fs::write(
            dir.join("2026-11.jsonl"),
            "{not json\n{\"type\":\"applied\",\"batch\":\"zz\",\"seq\":0,\"at\":0,\"error\":null}\n",
        )
        .unwrap();
        let h = j.load().unwrap();
        let ids: Vec<&str> = h.batches.iter().map(|b| b.id.as_str()).collect();
        assert_eq!(ids, ["new", "old"]);
        assert_eq!(h.skipped_lines, 2);
        assert!(dir.join("2026-10.jsonl").exists() && dir.join("2026-12.jsonl").exists());
        fs::remove_dir_all(&dir).unwrap();
    }
}
