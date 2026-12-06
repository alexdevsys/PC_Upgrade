//! Cleanup engine rules (PLAN phase 7, KNOWLEDGE_BASE §3.5, LEGACY_REVIEW §7).
//!
//! What may be cleaned is a closed list of knowledge-base entries
//! (`cleanup.toml`), each naming a known folder and a relative path. The
//! rules here are fixed in code and win over any entry:
//! - only the **content** of the folder is removed, never the folder itself;
//! - paths are checked against an allow-list per known folder;
//! - reparse points are never followed (the backends skip them);
//! - a file is only selected if it is old enough and matches the patterns.
//!
//! Nothing here touches the disk.

use crate::disk::CleanupKind;

/// Folder roots a cleanup entry may start from. Resolved by the backend with
/// `SHGetKnownFolderPath`, never from environment variables.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KnownFolder {
    LocalAppData,
    RoamingAppData,
    ProgramData,
    Windows,
}

/// How a cleanup entry's files are removed and when they are selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CleanupSpec {
    pub folder: KnownFolder,
    /// Relative path with `\` separators; `*` matches one whole segment.
    pub subpath: &'static str,
    /// File name patterns (`*`, `?`); empty = every file.
    pub include: &'static [&'static str],
    pub exclude: &'static [&'static str],
    /// Files modified more recently are left alone.
    pub min_age_hours: u32,
    /// Lower-case image names: while one runs, nothing is cleaned.
    pub owner_processes: &'static [&'static str],
    pub needs_admin: bool,
    /// The owner rebuilds it (a cache): the cost is a slower next start.
    pub regenerates: bool,
    /// Permanent deletion may be offered (always with confirmation).
    pub permanent_allowed: bool,
    /// Scan category shown in the disk view, if any.
    pub kind: Option<CleanupKind>,
}

/// Segment prefixes allowed under folders that hold the system itself.
/// Anything else under `Windows` or `ProgramData` is refused.
const WINDOWS_ALLOWED: &[&[&str]] = &[&["temp"], &["minidump"], &["livekernelreports"]];
const PROGRAMDATA_ALLOWED: &[&[&str]] =
    &[&["microsoft", "windows", "wer", "reportarchive"], &["microsoft", "windows", "wer", "reportqueue"]];
/// Never cleaned under the user's AppData, whatever an entry says.
const APPDATA_DENIED: &[&[&str]] = &[
    &["microsoft", "windows", "start menu"],
    &["microsoft", "credentials"],
    &["microsoft", "protect"],
    &["microsoft", "crypto"],
    &["microsoft", "vault"],
    &["packages"],
];

/// Checks an entry's location against the fixed rules. Used by the knowledge
/// base tests for every entry and by the backends before touching anything.
pub fn check_location(folder: KnownFolder, subpath: &str) -> Result<(), &'static str> {
    if subpath.is_empty() || subpath.chars().any(|c| c.is_control() || matches!(c, '/' | ':' | '"' | '<' | '>' | '|')) {
        return Err("subpath is empty or has forbidden characters");
    }
    let segs: Vec<String> = subpath.split('\\').map(str::to_lowercase).collect();
    for s in &segs {
        if s.is_empty() || s == "." || s == ".." || s.trim() != s {
            return Err("subpath has an empty, relative or padded segment");
        }
        if s.contains(['*', '?']) && s != "*" {
            return Err("a wildcard must be a whole segment");
        }
    }
    if segs[0] == "*" || segs.last().is_some_and(|s| s == "*") {
        return Err("the first and last segments must be names");
    }
    let starts_with = |prefix: &[&str]| prefix.len() <= segs.len() && prefix.iter().zip(&segs).all(|(p, s)| p == s);
    match folder {
        KnownFolder::Windows if !WINDOWS_ALLOWED.iter().any(|p| starts_with(p)) => {
            Err("not an allowed folder under Windows")
        }
        KnownFolder::ProgramData if !PROGRAMDATA_ALLOWED.iter().any(|p| starts_with(p)) => {
            Err("not an allowed folder under ProgramData")
        }
        KnownFolder::LocalAppData | KnownFolder::RoamingAppData if APPDATA_DENIED.iter().any(|p| starts_with(p)) => {
            Err("protected folder under AppData")
        }
        KnownFolder::LocalAppData | KnownFolder::RoamingAppData if segs[0] == "microsoft" && segs.len() < 3 => {
            Err("too broad under AppData\\Microsoft")
        }
        _ => Ok(()),
    }
}

/// Case-insensitive match of a file name against `*` / `?` patterns.
pub fn glob(pattern: &str, name: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let n: Vec<char> = name.to_lowercase().chars().collect();
    // Iterative matcher with single-star backtracking.
    let (mut pi, mut ni) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some((pi, ni));
            pi += 1;
        } else if let Some((sp, sn)) = star {
            pi = sp + 1;
            ni = sn + 1;
            star = Some((sp, sn + 1));
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|&c| c == '*')
}

impl CleanupSpec {
    /// Whether a file is cleaned: matches the patterns and is old enough.
    /// `age_secs` = `None` when the modification time is unknown (kept).
    pub fn selects(&self, name: &str, age_secs: Option<u64>) -> bool {
        let included = self.include.is_empty() || self.include.iter().any(|p| glob(p, name));
        let excluded = self.exclude.iter().any(|p| glob(p, name));
        let old_enough = age_secs.is_some_and(|a| a >= u64::from(self.min_age_hours) * 3600);
        included && !excluded && old_enough
    }

    /// The running process (lower-case image) that blocks the cleanup, if any.
    pub fn blocked_by<'a>(&self, running: impl IntoIterator<Item = &'a str>) -> Option<&'static str> {
        let running: Vec<String> = running.into_iter().map(str::to_lowercase).collect();
        self.owner_processes.iter().copied().find(|o| running.iter().any(|r| r == o))
    }
}

/// Files and bytes a cleanup would remove (or did not remove).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Tally {
    pub files: u64,
    pub bytes: u64,
}

impl Tally {
    pub fn add(&mut self, bytes: u64) {
        self.files += 1;
        self.bytes += bytes;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> CleanupSpec {
        CleanupSpec {
            folder: KnownFolder::LocalAppData,
            subpath: "Temp",
            include: &[],
            exclude: &["*.lock"],
            min_age_hours: 24,
            owner_processes: &["discord.exe"],
            needs_admin: false,
            regenerates: false,
            permanent_allowed: false,
            kind: None,
        }
    }

    #[test]
    fn glob_matches_like_windows_patterns() {
        assert!(glob("*", "anything.txt"));
        assert!(glob("*.TMP", "a.tmp"));
        assert!(glob("f_??????", "f_00a1b2"));
        assert!(!glob("f_??????", "f_00a1b"));
        assert!(glob("*cache*", "GPUCache.bin"));
        assert!(!glob("*.log", "a.log.txt"));
        assert!(glob("a*b*c", "aXXbYYc"));
    }

    #[test]
    fn selection_needs_age_patterns_and_known_time() {
        let s = spec();
        let day = 24 * 3600;
        assert!(s.selects("x.tmp", Some(day)));
        assert!(!s.selects("x.tmp", Some(day - 1)));
        assert!(!s.selects("x.tmp", None));
        assert!(!s.selects("session.LOCK", Some(day * 9)));
        let only_dmp = CleanupSpec { include: &["*.dmp"], ..s };
        assert!(only_dmp.selects("a.dmp", Some(day)));
        assert!(!only_dmp.selects("a.txt", Some(day)));
    }

    #[test]
    fn owner_process_blocks() {
        assert_eq!(spec().blocked_by(["explorer.exe", "Discord.exe"]), Some("discord.exe"));
        assert_eq!(spec().blocked_by(["explorer.exe"]), None);
    }

    #[test]
    fn location_rules() {
        use KnownFolder::*;
        for (f, p) in [
            (LocalAppData, "Temp"),
            (LocalAppData, r"Google\Chrome\User Data\*\Cache"),
            (LocalAppData, r"Microsoft\Windows\INetCache"),
            (Windows, "Temp"),
            (Windows, "Minidump"),
            (ProgramData, r"Microsoft\Windows\WER\ReportQueue"),
        ] {
            assert_eq!(check_location(f, p), Ok(()), "{p}");
        }
        for (f, p) in [
            (Windows, "System32"),
            (Windows, "Prefetch"),
            (Windows, r"Temp\..\System32"),
            (ProgramData, "Microsoft"),
            (LocalAppData, "Microsoft"),
            (LocalAppData, r"Microsoft\Credentials\x"),
            (RoamingAppData, r"Microsoft\Windows\Start Menu\Programs"),
            (LocalAppData, "*"),
            (LocalAppData, r"Google\*"),
            (LocalAppData, r"Go*gle\Cache"),
            (LocalAppData, r"C:\Temp"),
            (LocalAppData, r"Temp\\x"),
            (LocalAppData, ""),
            (LocalAppData, "Temp/x"),
        ] {
            assert!(check_location(f, p).is_err(), "{p}");
        }
    }
}
