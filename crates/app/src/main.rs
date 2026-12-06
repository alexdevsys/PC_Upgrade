//! `pc_upgrade.exe`: GUI entry point.
//!
//! Command line (all optional):
//! - `--demo`            use the simulated backend instead of this computer.
//! - `--renderer=NAME`   `glow` or `wgpu`, only in builds that contain both.
//! - `--lang=es|en`      override the Windows UI language.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![forbid(unsafe_code)]

mod app;
mod disk_view;
mod i18n;
mod inventory_view;
mod perf_view;
mod report;
mod sampler;
mod worker;

use eframe::egui;
use pcu_core::Backend;

use crate::app::PcUpgradeApp;
use crate::i18n::Lang;

#[derive(Debug, Default, PartialEq, Eq)]
struct Args {
    demo: bool,
    /// Only used when both renderers are compiled in.
    renderer: Option<String>,
    lang: Option<Lang>,
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Args {
    let mut out = Args::default();
    for arg in args {
        if arg == "--demo" {
            out.demo = true;
        } else if let Some(r) = arg.strip_prefix("--renderer=") {
            out.renderer = Some(r.to_ascii_lowercase());
        } else if let Some(l) = arg.strip_prefix("--lang=") {
            out.lang = match l.to_ascii_lowercase().as_str() {
                "es" => Some(Lang::Es),
                "en" => Some(Lang::En),
                _ => None,
            };
        }
        // Unknown arguments are ignored: the app never acts on free-form input.
    }
    out
}

fn main() -> eframe::Result {
    let args = parse_args(std::env::args().skip(1));
    let backend: Backend = if args.demo {
        pcu_sys_fake::backend(pcu_sys_fake::Scenario::gaming_desktop())
    } else {
        pcu_sys_windows::backend()
    };
    let lang = args.lang.unwrap_or_else(|| Lang::from_system(backend.system.ui_language()));
    run(&args, &backend, lang)
}

fn native_options(renderer: eframe::Renderer) -> eframe::NativeOptions {
    eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("PC_Upgrade")
            .with_inner_size([1120.0, 700.0])
            .with_min_inner_size([720.0, 480.0]),
        renderer,
        centered: true,
        ..Default::default()
    }
}

fn launch(backend: &Backend, lang: Lang, renderer: eframe::Renderer) -> eframe::Result {
    let backend = backend.clone();
    eframe::run_native(
        "PC_Upgrade",
        native_options(renderer),
        Box::new(move |cc| {
            Ok(Box::new(PcUpgradeApp::new(&cc.egui_ctx, backend, lang, pcu_sys_windows::APPLY_COMPILED)))
        }),
    )
}

/// Single renderer: eframe picks the only one compiled in.
#[cfg(not(all(feature = "renderer-glow", feature = "renderer-wgpu")))]
fn run(_args: &Args, backend: &Backend, lang: Lang) -> eframe::Result {
    launch(backend, lang, eframe::Renderer::default())
}

/// Both renderers (ADR-011): eframe has no automatic fallback (with both
/// features it simply defaults to wgpu), so glow is tried first and wgpu is
/// used only if the OpenGL context cannot be created.
#[cfg(all(feature = "renderer-glow", feature = "renderer-wgpu"))]
fn run(args: &Args, backend: &Backend, lang: Lang) -> eframe::Result {
    if args.renderer.as_deref() == Some("wgpu") {
        return launch(backend, lang, eframe::Renderer::Wgpu);
    }
    match launch(backend, lang, eframe::Renderer::Glow) {
        Err(e @ (eframe::Error::Glutin(_) | eframe::Error::NoGlutinConfigs(..) | eframe::Error::OpenGL(_))) => {
            eprintln!("glow renderer unavailable ({e}); falling back to wgpu");
            launch(backend, lang, eframe::Renderer::Wgpu)
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(list: &[&str]) -> Args {
        parse_args(list.iter().map(|s| (*s).to_owned()))
    }

    #[test]
    fn no_arguments_means_real_backend_and_system_language() {
        assert_eq!(parse(&[]), Args::default());
    }

    #[test]
    fn known_flags_are_parsed_and_unknown_ones_ignored() {
        let a = parse(&["--demo", "--lang=ES", "--renderer=WGPU", "--format-c"]);
        assert!(a.demo);
        assert_eq!(a.lang, Some(Lang::Es));
        assert_eq!(a.renderer.as_deref(), Some("wgpu"));
    }

    #[test]
    fn invalid_language_falls_back_to_system() {
        assert_eq!(parse(&["--lang=xx"]).lang, None);
    }
}
