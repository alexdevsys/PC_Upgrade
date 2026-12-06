//! Action engine: preview, apply a batch, revert (SAFETY §3).
//!
//! Backends implement two small traits. [`StateReader`] only reads and is
//! part of every [`crate::Backend`] (previews work in read-only builds).
//! [`Applier`] writes; the real one exists only with the `apply` feature and
//! is never stored in `Backend`.

use std::sync::atomic::{AtomicU32, Ordering};

use crate::SysError;
use crate::action::{Action, State};
use crate::journal::{Journal, Record, RestorePoint, StepRecord};
use crate::time::now_secs;

/// Reads the current state of an action's subject. Never writes.
pub trait StateReader: Send + Sync {
    fn read_state(&self, action: &Action) -> Result<State, SysError>;
}

/// Writes subject states. Only the simulated backend, and the real one built
/// with `apply`, implement it.
pub trait Applier: StateReader {
    /// Sets the subject of `action` to `state` (its target, or a prior state
    /// when reverting). Callers have checked `action.accepts(state)`.
    fn write_state(&self, action: &Action, state: &State) -> Result<(), SysError>;

    /// Creates a system restore point (needs elevation).
    fn create_restore_point(&self, description: &str) -> Result<RestorePoint, SysError>;

    /// An elevated session is active (shown in the UI, SAFETY §5).
    fn elevated(&self) -> bool {
        false
    }
}

/// What an action would change, read without writing anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preview {
    pub current: Result<State, SysError>,
    pub target: State,
}

impl Preview {
    pub fn read(reader: &dyn StateReader, action: &Action) -> Self {
        let current = action.validate().and_then(|()| reader.read_state(action));
        Self { current, target: action.target() }
    }

    /// Already in the target state: applying would do nothing.
    pub fn no_change(&self) -> bool {
        self.current.as_ref().is_ok_and(|c| *c == self.target)
    }
}

#[derive(Debug, Clone)]
pub struct BatchRequest {
    pub description: String,
    pub actions: Vec<Action>,
    /// Create a restore point first (default in the UI; SAFETY §3.4).
    pub restore_point: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepOutcome {
    Applied {
        prior: State,
        /// For changes the app cannot revert (cleanup): the state read right
        /// after, e.g. the files left because they were in use.
        after: Option<State>,
    },
    /// Already in the target state: nothing written.
    Unchanged,
    Failed(SysError),
    /// Not attempted because an earlier step failed.
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchOutcome {
    pub batch_id: String,
    pub restore_point: Option<Result<RestorePoint, SysError>>,
    /// One per requested action, in order.
    pub steps: Vec<StepOutcome>,
    /// The batch stopped before the end (a failure, or the restore point failed).
    pub aborted: bool,
}

impl BatchOutcome {
    pub fn applied(&self) -> usize {
        self.steps.iter().filter(|s| matches!(s, StepOutcome::Applied { .. })).count()
    }
}

fn new_batch_id() -> String {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    format!("{ms:x}-{:x}-{:x}", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed))
}

/// Applies `req` in order (SAFETY §3.4-§3.6): validates everything first,
/// journals the batch, creates the restore point, then for each action reads
/// the prior state, journals the intent, writes, journals the result. The
/// first failure stops the batch; what was applied stays journaled and can be
/// reverted. Returns `Err` (with nothing applied) if the request is invalid
/// or the journal cannot be written.
pub fn run_batch(
    applier: &dyn Applier,
    journal: &Journal,
    req: &BatchRequest,
    mut progress: impl FnMut(usize),
) -> Result<BatchOutcome, SysError> {
    for a in &req.actions {
        a.validate()?;
    }
    let batch = new_batch_id();
    journal.append(&Record::BatchStart {
        batch: batch.clone(),
        at: now_secs(),
        description: req.description.clone(),
        actions: u32::try_from(req.actions.len()).unwrap_or(u32::MAX),
    })?;
    let mut out = BatchOutcome { batch_id: batch.clone(), restore_point: None, steps: Vec::new(), aborted: false };

    if req.restore_point {
        let rp = applier.create_restore_point(&req.description);
        // A failed journal line here is not worth aborting for: the batch start is already there.
        let _ = journal.append(&Record::RestorePoint {
            batch: batch.clone(),
            at: now_secs(),
            outcome: rp.clone().map_err(|e| e.to_string()),
        });
        let failed = rp.is_err();
        out.restore_point = Some(rp);
        if failed {
            // No safety net (or UAC declined): nothing is applied.
            out.aborted = true;
            out.steps = vec![StepOutcome::Skipped; req.actions.len()];
            let _ = journal.append(&Record::BatchEnd { batch, at: now_secs(), aborted: true });
            return Ok(out);
        }
    }

    for (seq, action) in req.actions.iter().enumerate() {
        progress(seq);
        if out.aborted {
            out.steps.push(StepOutcome::Skipped);
            continue;
        }
        let step = apply_one(applier, journal, &batch, u32::try_from(seq).unwrap_or(u32::MAX), action);
        out.aborted = matches!(step, StepOutcome::Failed(_));
        out.steps.push(step);
    }
    let _ = journal.append(&Record::BatchEnd { batch, at: now_secs(), aborted: out.aborted });
    Ok(out)
}

fn apply_one(applier: &dyn Applier, journal: &Journal, batch: &str, seq: u32, action: &Action) -> StepOutcome {
    let prior = match applier.read_state(action) {
        Ok(p) => p,
        Err(e) => return StepOutcome::Failed(e),
    };
    let target = action.target();
    if prior == target {
        return StepOutcome::Unchanged;
    }
    if action.revertible() && !action.accepts(&prior) {
        // A state we could not write back must not be overwritten.
        return StepOutcome::Failed(SysError::Unsupported);
    }
    let intent =
        Record::Intent { batch: batch.to_owned(), seq, at: now_secs(), action: action.clone(), prior: prior.clone() };
    if let Err(e) = journal.append(&intent) {
        return StepOutcome::Failed(e);
    }
    let result = applier.write_state(action, &target);
    let after = match &result {
        Ok(()) if !action.revertible() => applier.read_state(action).ok(),
        _ => None,
    };
    let _ = journal.append(&Record::Applied {
        batch: batch.to_owned(),
        seq,
        at: now_secs(),
        error: result.as_ref().err().map(ToString::to_string),
        after: after.clone(),
    });
    match result {
        Ok(()) => StepOutcome::Applied { prior, after },
        Err(e) => StepOutcome::Failed(e),
    }
}

/// One change to undo: its batch, journal step and the state to restore.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevertItem {
    pub batch: String,
    pub seq: u32,
    pub action: Action,
    pub prior: State,
}

impl RevertItem {
    pub fn from_step(batch: &str, step: &StepRecord) -> Self {
        Self { batch: batch.to_owned(), seq: step.seq, action: step.action.clone(), prior: step.prior.clone() }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RevertOutcome {
    Reverted,
    /// Already back in the prior state (e.g. an interrupted step that never wrote).
    AlreadyPrior,
    /// Something else changed it since: left alone, the user decides.
    ChangedSince(State),
    Failed(SysError),
}

/// Reverts `items` last-to-first. Each one is only written back if the
/// subject is still in the state the action left it in.
pub fn revert(applier: &dyn Applier, journal: &Journal, items: &[RevertItem]) -> Vec<RevertOutcome> {
    let mut out: Vec<RevertOutcome> = items
        .iter()
        .rev()
        .map(|item| {
            let outcome = revert_one(applier, item);
            let error = match &outcome {
                RevertOutcome::Reverted | RevertOutcome::AlreadyPrior => Some(None),
                RevertOutcome::Failed(e) => Some(Some(e.to_string())),
                RevertOutcome::ChangedSince(_) => None,
            };
            if let Some(error) = error {
                let _ = journal.append(&Record::Reverted {
                    batch: item.batch.clone(),
                    seq: item.seq,
                    at: now_secs(),
                    error,
                });
            }
            outcome
        })
        .collect();
    out.reverse();
    out
}

fn revert_one(applier: &dyn Applier, item: &RevertItem) -> RevertOutcome {
    if !item.action.revertible() {
        return RevertOutcome::Failed(SysError::Unsupported);
    }
    if let Err(e) = item.action.validate() {
        return RevertOutcome::Failed(e);
    }
    if !item.action.accepts(&item.prior) {
        return RevertOutcome::Failed(SysError::Invalid("prior state does not match the action"));
    }
    let current = match applier.read_state(&item.action) {
        Ok(c) => c,
        Err(e) => return RevertOutcome::Failed(e),
    };
    if current == item.prior {
        return RevertOutcome::AlreadyPrior;
    }
    if current != item.action.target() {
        return RevertOutcome::ChangedSince(current);
    }
    match applier.write_state(&item.action, &item.prior) {
        Ok(()) => RevertOutcome::Reverted,
        Err(e) => RevertOutcome::Failed(e),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use super::*;
    use crate::action::ServiceStart;

    /// Minimal in-memory applier for engine tests (the full one is `sys-fake`).
    #[derive(Debug, Default)]
    pub struct MemApplier {
        pub states: Mutex<HashMap<String, State>>,
        pub fail_on: Option<String>,
        pub restore_fails: bool,
        pub writes: Mutex<u32>,
    }

    impl MemApplier {
        pub fn with(items: &[(&Action, State)]) -> Self {
            let m = Self::default();
            for (a, s) in items {
                m.states.lock().unwrap().insert(a.subject_key(), s.clone());
            }
            m
        }
        pub fn get(&self, a: &Action) -> Option<State> {
            self.states.lock().unwrap().get(&a.subject_key()).cloned()
        }
    }

    impl StateReader for MemApplier {
        fn read_state(&self, a: &Action) -> Result<State, SysError> {
            self.get(a).ok_or(SysError::NotFound)
        }
    }

    impl Applier for MemApplier {
        fn write_state(&self, a: &Action, s: &State) -> Result<(), SysError> {
            if self.fail_on.as_deref() == Some(&a.subject_key()) {
                return Err(SysError::AccessDenied);
            }
            *self.writes.lock().unwrap() += 1;
            self.states.lock().unwrap().insert(a.subject_key(), s.clone());
            Ok(())
        }
        fn create_restore_point(&self, _: &str) -> Result<RestorePoint, SysError> {
            if self.restore_fails { Err(SysError::Cancelled) } else { Ok(RestorePoint::Created) }
        }
    }

    pub fn svc(name: &str, to: ServiceStart) -> Action {
        Action::SetServiceStart { service: name.into(), to }
    }

    fn req(actions: Vec<Action>) -> BatchRequest {
        BatchRequest { description: "test".into(), actions, restore_point: true }
    }

    #[test]
    fn applies_journals_and_reverts() {
        let a = svc("A", ServiceStart::Disabled);
        let b = Action::SetTaskEnabled { path: r"\T".into(), enabled: false };
        let m = MemApplier::with(&[(&a, State::ServiceStart(ServiceStart::Auto)), (&b, State::Enabled(true))]);
        let j = Journal::in_memory();
        let mut seen = Vec::new();
        let out = run_batch(&m, &j, &req(vec![a.clone(), b.clone()]), |i| seen.push(i)).unwrap();
        assert_eq!(seen, [0, 1]);
        assert_eq!(out.restore_point, Some(Ok(RestorePoint::Created)));
        assert_eq!(out.applied(), 2);
        assert!(!out.aborted);
        assert_eq!(m.get(&a), Some(State::ServiceStart(ServiceStart::Disabled)));

        let h = j.load().unwrap();
        let batch = &h.batches[0];
        assert!(!batch.interrupted());
        assert_eq!(batch.restore_point, Some(Ok(RestorePoint::Created)));
        let items: Vec<RevertItem> = batch.revertible_steps().map(|s| RevertItem::from_step(&batch.id, s)).collect();
        assert_eq!(revert(&m, &j, &items), [RevertOutcome::Reverted, RevertOutcome::Reverted]);
        assert_eq!(m.get(&a), Some(State::ServiceStart(ServiceStart::Auto)));
        assert_eq!(m.get(&b), Some(State::Enabled(true)));
        assert_eq!(j.load().unwrap().batches[0].revertible_steps().count(), 0);
    }

    #[test]
    fn first_failure_stops_the_batch() {
        let a = svc("A", ServiceStart::Manual);
        let b = svc("B", ServiceStart::Manual);
        let c = svc("C", ServiceStart::Manual);
        let auto = State::ServiceStart(ServiceStart::Auto);
        let mut m = MemApplier::with(&[(&a, auto.clone()), (&b, auto.clone()), (&c, auto.clone())]);
        m.fail_on = Some(b.subject_key());
        let j = Journal::in_memory();
        let out = run_batch(&m, &j, &req(vec![a.clone(), b, c.clone()]), |_| {}).unwrap();
        assert!(out.aborted);
        assert!(matches!(out.steps[0], StepOutcome::Applied { .. }));
        assert_eq!(out.steps[1], StepOutcome::Failed(SysError::AccessDenied));
        assert_eq!(out.steps[2], StepOutcome::Skipped);
        assert_eq!(m.get(&c), Some(auto));
        let batch = &j.load().unwrap().batches[0];
        assert_eq!(batch.aborted, Some(true));
        assert_eq!(batch.revertible_steps().count(), 1, "only the applied one");
    }

    #[test]
    fn failed_restore_point_applies_nothing() {
        let a = svc("A", ServiceStart::Manual);
        let mut m = MemApplier::with(&[(&a, State::ServiceStart(ServiceStart::Auto))]);
        m.restore_fails = true;
        let out = run_batch(&m, &Journal::in_memory(), &req(vec![a]), |_| {}).unwrap();
        assert!(out.aborted);
        assert_eq!(out.steps, [StepOutcome::Skipped]);
        assert_eq!(*m.writes.lock().unwrap(), 0);
    }

    #[test]
    fn invalid_batches_are_rejected_before_anything_happens() {
        let m = MemApplier::default();
        let j = Journal::in_memory();
        let bad = svc("", ServiceStart::Manual);
        assert!(run_batch(&m, &j, &req(vec![bad]), |_| {}).is_err());
        assert!(j.load().unwrap().batches.is_empty());
    }

    #[test]
    fn unchanged_actions_write_nothing() {
        let a = svc("A", ServiceStart::Manual);
        let m = MemApplier::with(&[(&a, State::ServiceStart(ServiceStart::Manual))]);
        let out = run_batch(&m, &Journal::in_memory(), &req(vec![a.clone()]), |_| {}).unwrap();
        assert_eq!(out.steps, [StepOutcome::Unchanged]);
        assert_eq!(*m.writes.lock().unwrap(), 0);
        assert!(Preview::read(&m, &a).no_change());
    }

    #[test]
    fn revert_leaves_alone_what_changed_since() {
        let a = svc("A", ServiceStart::Disabled);
        let m = MemApplier::with(&[(&a, State::ServiceStart(ServiceStart::Auto))]);
        let j = Journal::in_memory();
        run_batch(&m, &j, &req(vec![a.clone()]), |_| {}).unwrap();
        // The user changed it by hand afterwards.
        m.states.lock().unwrap().insert(a.subject_key(), State::ServiceStart(ServiceStart::Manual));
        let batch = &j.load().unwrap().batches[0];
        let items: Vec<RevertItem> = batch.revertible_steps().map(|s| RevertItem::from_step(&batch.id, s)).collect();
        assert_eq!(revert(&m, &j, &items), [RevertOutcome::ChangedSince(State::ServiceStart(ServiceStart::Manual))]);
        assert_eq!(m.get(&a), Some(State::ServiceStart(ServiceStart::Manual)));
        assert_eq!(j.load().unwrap().batches[0].revertible_steps().count(), 1, "still offered");
    }

    #[test]
    fn cleanup_steps_record_what_is_left_and_are_never_reverted() {
        let clean = Action::CleanFolder { id: "user-temp".into(), admin: false, permanent: false };
        let m = MemApplier::with(&[(&clean, State::Files { files: 10, bytes: 1000 })]);
        let j = Journal::in_memory();
        let out = run_batch(&m, &j, &req(vec![clean.clone()]), |_| {}).unwrap();
        let empty = State::Files { files: 0, bytes: 0 };
        assert_eq!(
            out.steps,
            [StepOutcome::Applied { prior: State::Files { files: 10, bytes: 1000 }, after: Some(empty.clone()) }]
        );
        let batch = &j.load().unwrap().batches[0];
        assert_eq!(batch.steps[0].after, Some(empty));
        assert_eq!(batch.revertible_steps().count(), 0);
        let item = RevertItem::from_step(&batch.id, &batch.steps[0]);
        assert_eq!(revert(&m, &j, &[item]), [RevertOutcome::Failed(SysError::Unsupported)]);
        // Nothing left to clean: no change.
        let again = run_batch(&m, &j, &req(vec![clean]), |_| {}).unwrap();
        assert_eq!(again.steps, [StepOutcome::Unchanged]);
    }

    #[test]
    fn interrupted_step_that_never_wrote_reverts_as_already_prior() {
        let a = svc("A", ServiceStart::Disabled);
        let m = MemApplier::with(&[(&a, State::ServiceStart(ServiceStart::Auto))]);
        let item = RevertItem { batch: "x".into(), seq: 0, action: a, prior: State::ServiceStart(ServiceStart::Auto) };
        assert_eq!(revert(&m, &Journal::in_memory(), &[item]), [RevertOutcome::AlreadyPrior]);
        assert_eq!(*m.writes.lock().unwrap(), 0);
    }
}
