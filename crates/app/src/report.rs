//! Report export (PLAN phase 3): Markdown for people, JSON for tools.
//!
//! Privacy rule: no file paths (they contain the user name), no user or
//! computer name, no PIDs, no window titles. Only what a diagnosis needs.

use std::fmt::Write as _;

use pcu_core::SystemInfo;
use pcu_core::diagnose::{AntivirusProduct, Finding, Severity};
use pcu_core::group::{AppGroup, AppKind};
use pcu_core::perf::PerfSample;

use crate::i18n::{Lang, finding_text, format_bytes, format_percent, format_rate};

const TOP_N: usize = 10;

#[derive(Debug, Clone, Copy)]
pub struct ReportInput<'a> {
    pub lang: Lang,
    pub demo: bool,
    pub system: Option<&'a SystemInfo>,
    pub sample: &'a PerfSample,
    pub groups: &'a [AppGroup],
    pub findings: &'a [Finding],
    pub antivirus: Option<&'a [AntivirusProduct]>,
    /// Seconds since the Unix epoch (UTC).
    pub now_unix: u64,
}

fn top(groups: &[AppGroup], key: impl Fn(&AppGroup) -> f64) -> Vec<&AppGroup> {
    let mut v: Vec<&AppGroup> = groups.iter().collect();
    v.sort_by(|a, b| key(b).total_cmp(&key(a)));
    v.truncate(TOP_N);
    v
}

fn severity_label(lang: Lang, s: Severity) -> &'static str {
    let st = lang.strings();
    match s {
        Severity::Info => st.sev_info,
        Severity::Warning => st.sev_warning,
        Severity::Problem => st.sev_problem,
    }
}

fn severity_id(s: Severity) -> &'static str {
    match s {
        Severity::Info => "info",
        Severity::Warning => "warning",
        Severity::Problem => "problem",
    }
}

fn kind_id(k: AppKind) -> &'static str {
    match k {
        AppKind::App => "app",
        AppKind::Service => "service",
        AppKind::Windows => "windows",
    }
}

/// `YYYY-MM-DD HH:MM UTC` without a date library (days-from-civil inverse).
pub fn utc_timestamp(unix: u64) -> String {
    let days = (unix / 86_400) as i64;
    let secs = unix % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02} UTC", secs / 3600, secs % 3600 / 60)
}

fn md_cell(s: &str) -> String {
    s.replace('|', "\\|").replace(['\n', '\r'], " ")
}

pub fn markdown(r: &ReportInput<'_>) -> String {
    let l = r.lang;
    let s = l.strings();
    let mut out = String::new();
    let _ = writeln!(out, "# {}\n", s.report_title);
    let _ = writeln!(out, "- {}: {}", s.report_generated, utc_timestamp(r.now_unix));
    let _ = writeln!(out, "- PC_Upgrade v{}", env!("CARGO_PKG_VERSION"));
    if r.demo {
        let _ = writeln!(out, "- **{}**", s.report_source_demo);
    }
    let _ = writeln!(out, "- {}\n", s.report_privacy_note);

    if let Some(info) = r.system {
        let _ = writeln!(out, "## {}\n", s.report_system);
        let os = format!("{} {} {}", info.os_name, info.os_edition, info.os_display_version);
        for (k, v) in [
            (s.field_os, os.trim().to_owned()),
            (s.field_build, format!("{}.{}", info.os_build, info.os_revision)),
            (s.field_cpu, info.cpu_name.clone()),
            (s.field_threads, info.logical_cpus.to_string()),
            (s.field_ram, format_bytes(l, info.total_ram_bytes)),
        ] {
            let _ = writeln!(out, "- {k}: {v}");
        }
        out.push('\n');
    }

    let m = &r.sample.memory;
    let _ = writeln!(out, "## {}\n", s.report_state);
    let _ = writeln!(out, "- {}: {}", s.sys_cpu, format_percent(l, r.sample.cpu_percent));
    let _ = writeln!(
        out,
        "- {}: {} / {} ({})",
        s.sys_memory,
        format_bytes(l, m.used()),
        format_bytes(l, m.total),
        format_percent(l, m.load_percent())
    );
    let _ =
        writeln!(out, "- {}: {} / {}", s.sys_commit, format_bytes(l, m.commit_total), format_bytes(l, m.commit_limit));
    if let Some(f) = r.sample.hard_faults_per_sec {
        let _ = writeln!(out, "- {}: {f:.0}/s", s.sys_hard_faults);
    }
    for d in &r.sample.disks {
        let _ = writeln!(
            out,
            "- {} {} — {} {}",
            s.sys_disk,
            d.name,
            s.sys_disk_active,
            format_percent(l, d.active_percent)
        );
    }
    if let (Some(rx), Some(tx)) = (r.sample.net_rx_per_sec, r.sample.net_tx_per_sec) {
        let _ = writeln!(out, "- {}: ↓ {} · ↑ {}", s.sys_network, format_rate(l, rx), format_rate(l, tx));
    }
    out.push('\n');

    let _ = writeln!(out, "## {}\n", s.report_findings);
    if r.findings.is_empty() {
        let _ = writeln!(out, "{}\n", s.report_none);
    }
    for f in r.findings {
        let text = finding_text(l, f);
        let _ = writeln!(out, "### [{}] {}\n", severity_label(l, f.severity()), text.title);
        let _ = writeln!(out, "{}\n", text.detail);
        let _ = writeln!(out, "**{}:** {}\n", s.diag_recommendation, text.advice);
    }

    if let Some(av) = r.antivirus {
        let _ = writeln!(out, "## {}\n", s.diag_antivirus);
        if av.is_empty() {
            let _ = writeln!(out, "{}\n", s.report_none);
        }
        for p in av {
            let _ = writeln!(out, "- {}: {}", p.name, av_state(l, p));
        }
        out.push('\n');
    }

    for (title, list) in [
        (s.report_top_memory, top(r.groups, |g| g.private_working_set as f64)),
        (s.report_top_cpu, top(r.groups, |g| f64::from(g.cpu_percent))),
    ] {
        let _ = writeln!(out, "## {title}\n");
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} |",
            s.col_name, s.col_publisher, s.col_processes, s.col_cpu, s.col_memory
        );
        let _ = writeln!(out, "|---|---|--:|--:|--:|");
        for g in list {
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} | {} |",
                md_cell(&g.name),
                md_cell(g.publisher.as_deref().unwrap_or("")),
                g.pids.len(),
                format_percent(l, g.cpu_percent),
                format_bytes(l, g.private_working_set)
            );
        }
        out.push('\n');
    }
    out
}

fn av_state(lang: Lang, p: &AntivirusProduct) -> String {
    let s = lang.strings();
    let mut state = (if p.enabled { s.av_enabled } else { s.av_disabled }).to_owned();
    if p.enabled && !p.up_to_date {
        state = format!("{state}, {}", s.av_outdated);
    }
    state
}

fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn json_f(v: f64) -> String {
    if v.is_finite() { format!("{v:.2}") } else { "null".into() }
}

fn json_opt_f(v: Option<f64>) -> String {
    v.map_or_else(|| "null".into(), json_f)
}

/// Machine-readable report: English keys and raw numbers (bytes, percent);
/// finding texts in the chosen language next to a stable `id`.
pub fn json(r: &ReportInput<'_>) -> String {
    let l = r.lang;
    let mut o = String::from("{\n");
    let _ = writeln!(o, "  \"format\": \"pc_upgrade.report/1\",");
    let _ = writeln!(o, "  \"app_version\": {},", json_str(env!("CARGO_PKG_VERSION")));
    let _ = writeln!(o, "  \"generated_utc\": {},", json_str(&utc_timestamp(r.now_unix)));
    let _ = writeln!(o, "  \"simulated\": {},", r.demo);
    match r.system {
        Some(i) => {
            let _ = writeln!(
                o,
                "  \"system\": {{\"os\": {}, \"edition\": {}, \"version\": {}, \"build\": {}, \"revision\": {}, \"cpu\": {}, \"logical_cpus\": {}, \"ram_bytes\": {}}},",
                json_str(&i.os_name),
                json_str(&i.os_edition),
                json_str(&i.os_display_version),
                i.os_build,
                i.os_revision,
                json_str(&i.cpu_name),
                i.logical_cpus,
                i.total_ram_bytes
            );
        }
        None => o.push_str("  \"system\": null,\n"),
    }
    let s = r.sample;
    let m = &s.memory;
    let disks: Vec<String> = s
        .disks
        .iter()
        .map(|d| {
            format!("{{\"name\": {}, \"active_percent\": {}}}", json_str(&d.name), json_f(f64::from(d.active_percent)))
        })
        .collect();
    let _ = writeln!(
        o,
        "  \"state\": {{\"cpu_percent\": {}, \"memory_total\": {}, \"memory_available\": {}, \"commit_total\": {}, \"commit_limit\": {}, \"hard_faults_per_sec\": {}, \"net_rx_per_sec\": {}, \"net_tx_per_sec\": {}, \"disks\": [{}]}},",
        json_f(f64::from(s.cpu_percent)),
        m.total,
        m.available,
        m.commit_total,
        m.commit_limit,
        json_opt_f(s.hard_faults_per_sec),
        json_opt_f(s.net_rx_per_sec),
        json_opt_f(s.net_tx_per_sec),
        disks.join(", ")
    );
    let findings: Vec<String> = r
        .findings
        .iter()
        .map(|f| {
            let t = finding_text(l, f);
            format!(
                "    {{\"id\": {}, \"severity\": {}, \"title\": {}, \"detail\": {}, \"advice\": {}}}",
                json_str(f.id()),
                json_str(severity_id(f.severity())),
                json_str(&t.title),
                json_str(&t.detail),
                json_str(&t.advice)
            )
        })
        .collect();
    let _ = writeln!(o, "  \"findings\": [\n{}\n  ],", findings.join(",\n"));
    match r.antivirus {
        Some(av) => {
            let items: Vec<String> = av
                .iter()
                .map(|p| {
                    format!(
                        "{{\"name\": {}, \"enabled\": {}, \"up_to_date\": {}}}",
                        json_str(&p.name),
                        p.enabled,
                        p.up_to_date
                    )
                })
                .collect();
            let _ = writeln!(o, "  \"antivirus\": [{}],", items.join(", "));
        }
        None => o.push_str("  \"antivirus\": null,\n"),
    }
    let mut groups: Vec<&AppGroup> = top(r.groups, |g| g.private_working_set as f64);
    for g in top(r.groups, |g| f64::from(g.cpu_percent)) {
        if !groups.iter().any(|x| x.key == g.key) {
            groups.push(g);
        }
    }
    let apps: Vec<String> = groups
        .iter()
        .map(|g| {
            format!(
                "    {{\"name\": {}, \"publisher\": {}, \"kind\": {}, \"processes\": {}, \"cpu_percent\": {}, \"private_working_set\": {}, \"io_bytes_per_sec\": {}}}",
                json_str(&g.name),
                g.publisher.as_deref().map_or_else(|| "null".into(), json_str),
                json_str(kind_id(g.kind())),
                g.pids.len(),
                json_f(f64::from(g.cpu_percent)),
                g.private_working_set,
                json_f(g.io_bytes_per_sec)
            )
        })
        .collect();
    let _ = writeln!(o, "  \"top_applications\": [\n{}\n  ]", apps.join(",\n"));
    o.push_str("}\n");
    o
}

/// Default file name for the save dialog.
pub fn default_file_name(now_unix: u64, ext: &str) -> String {
    let date = utc_timestamp(now_unix);
    format!("PC_Upgrade_{}.{ext}", &date[..10])
}

#[cfg(test)]
mod tests {
    use pcu_core::diagnose::{DiagnosticContext, diagnose};
    use pcu_core::group::{CpuAverager, group_processes};
    use pcu_core::perf::{PerfOptions, PerfTracker};
    use pcu_sys_fake::{FakeSystem, Scenario};

    use super::*;

    fn with_report(lang: Lang, f: impl FnOnce(&ReportInput<'_>)) {
        let fake = FakeSystem::new(Scenario::gaming_desktop());
        let info = pcu_core::SystemInfoSource::system_info(&fake).unwrap();
        let mut probe = pcu_core::perf::PerfSource::open(&fake, PerfOptions::default()).unwrap();
        let mut t = PerfTracker::new();
        t.update(probe.snapshot().unwrap());
        let sample = t.update(probe.snapshot().unwrap()).unwrap();
        let groups = group_processes(&sample);
        let mut cpu = CpuAverager::new();
        cpu.update(&groups);
        let av = pcu_core::diagnose::DiagnosticsSource::antivirus_products(&fake).unwrap();
        let findings = diagnose(&DiagnosticContext {
            sample: &sample,
            groups: &groups,
            history: &[],
            cpu: &cpu,
            antivirus: Some(&av),
            extensions: &[],
            known: pcu_knowledge::known_process,
        });
        let input = ReportInput {
            lang,
            demo: true,
            system: Some(&info),
            sample: &sample,
            groups: &groups,
            findings: &findings,
            antivirus: Some(&av),
            now_unix: 1_765_000_000,
        };
        f(&input);
    }

    #[test]
    fn timestamp_is_correct() {
        assert_eq!(utc_timestamp(0), "1970-01-01 00:00 UTC");
        assert_eq!(utc_timestamp(951_782_400), "2000-02-29 00:00 UTC");
        assert_eq!(utc_timestamp(1_765_000_000), "2025-12-06 05:46 UTC");
        assert_eq!(default_file_name(0, "md"), "PC_Upgrade_1970-01-01.md");
    }

    #[test]
    fn reports_contain_findings_and_no_paths() {
        for lang in Lang::ALL {
            with_report(lang, |r| {
                let md = markdown(r);
                let js = json(r);
                for text in [&md, &js] {
                    assert!(!text.contains(":\\"), "a path leaked into the report");
                    assert!(!text.contains("Users"), "the user folder leaked");
                }
                assert!(md.contains("Demo AV"));
                assert!(js.contains("\"id\": \"multiple_antivirus\""));
                assert!(js.contains("\"simulated\": true"));
            });
        }
    }

    #[test]
    fn json_is_balanced_and_escaped() {
        assert_eq!(json_str("a\"b\\c\n"), "\"a\\\"b\\\\c\\n\"");
        with_report(Lang::En, |r| {
            let js = json(r);
            let opens = js.matches(['{', '[']).count();
            let closes = js.matches(['}', ']']).count();
            assert_eq!(opens, closes);
        });
    }
}
