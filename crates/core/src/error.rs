use std::fmt;

/// Error returned by every backend call (ARCHITECTURE §3).
///
/// `AccessDenied` is not a failure from the user's point of view: the UI shows
/// it as "requires administrator" next to the affected item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SysError {
    AccessDenied,
    NotFound,
    Unsupported,
    Cancelled,
    /// A program that owns the files is running (cleanup): close it and retry.
    InUse,
    /// A request was refused before touching the system (malformed or not allowed).
    Invalid(&'static str),
    /// Any other Win32/NTSTATUS/HRESULT code, plus a short context string.
    Other {
        code: i64,
        context: &'static str,
    },
}

impl fmt::Display for SysError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AccessDenied => f.write_str("access denied"),
            Self::NotFound => f.write_str("not found"),
            Self::Unsupported => f.write_str("not supported"),
            Self::Cancelled => f.write_str("cancelled"),
            Self::InUse => f.write_str("in use by a running program"),
            Self::Invalid(why) => write!(f, "invalid request: {why}"),
            Self::Other { code, context } => write!(f, "{context} (code {code:#x})"),
        }
    }
}

impl std::error::Error for SysError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_other_includes_context_and_hex_code() {
        let e = SysError::Other { code: 0x57, context: "RegGetValueW" };
        assert_eq!(e.to_string(), "RegGetValueW (code 0x57)");
    }
}
