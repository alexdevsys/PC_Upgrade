/// Execution mode shown permanently in the UI (SAFETY §1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// Only reads the system. The only mode available without the `apply` feature.
    #[default]
    ReadOnly,
    /// Computes and previews actions without applying them.
    DryRun,
    /// Applies confirmed actions. Only reachable in builds with the `apply` feature.
    Apply,
}

impl Mode {
    /// Modes this build can offer. Builds without `apply` never offer [`Mode::Apply`].
    pub fn available(apply_compiled: bool) -> &'static [Mode] {
        if apply_compiled { &[Mode::ReadOnly, Mode::DryRun, Mode::Apply] } else { &[Mode::ReadOnly, Mode::DryRun] }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_is_never_offered_without_the_feature() {
        assert!(!Mode::available(false).contains(&Mode::Apply));
        assert!(Mode::available(true).contains(&Mode::Apply));
    }

    #[test]
    fn default_is_read_only() {
        assert_eq!(Mode::default(), Mode::ReadOnly);
    }
}
