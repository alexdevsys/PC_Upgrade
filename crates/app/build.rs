//! Embeds `pc_upgrade.manifest` (asInvoker, PerMonitorV2 DPI, long paths) using
//! the MSVC linker directly: no resource compiler or extra build dependency.

fn main() {
    println!("cargo:rerun-if-changed=pc_upgrade.manifest");
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" || target_env != "msvc" {
        return;
    }
    let dir = std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo");
    let manifest = std::path::Path::new(&dir).join("pc_upgrade.manifest");
    println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}", manifest.display());
    // The UAC level comes from our manifest; stop link.exe from adding a second one.
    println!("cargo:rustc-link-arg-bins=/MANIFESTUAC:NO");
}
