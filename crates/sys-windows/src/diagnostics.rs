//! One-off readings for the detectors (WINDOWS_APIS §18): antivirus products
//! from Security Center (WMI) and browser extension counts (folder listing).

use std::path::Path;

use pcu_core::SysError;
use pcu_core::diagnose::{AntivirusProduct, BrowserExtensions, DiagnosticsSource};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoSetProxyBlanket, CoUninitialize,
    EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE};
use windows::Win32::System::Variant::{VARIANT, VT_BSTR, VT_I4, VT_UI4, VariantClear};
use windows::Win32::System::Wmi::{
    IWbemClassObject, IWbemLocator, WBEM_FLAG_FORWARD_ONLY, WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_INFINITE, WbemLocator,
};
use windows::core::{BSTR, PCWSTR, w};

#[derive(Debug, Clone, Copy, Default)]
pub struct WindowsDiagnostics;

impl DiagnosticsSource for WindowsDiagnostics {
    fn antivirus_products(&self) -> Result<Vec<AntivirusProduct>, SysError> {
        // SAFETY: COM is initialised for this (worker) thread and released below.
        let init = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let result = query_security_center();
        if init.is_ok() {
            // SAFETY: balances the successful CoInitializeEx above.
            unsafe { CoUninitialize() };
        }
        result
    }

    fn browser_extensions(&self) -> Vec<BrowserExtensions> {
        let local = std::env::var_os("LOCALAPPDATA");
        let roaming = std::env::var_os("APPDATA");
        let mut out = Vec::new();
        if let Some(local) = local.as_deref().map(Path::new) {
            for (image, rel) in [
                ("chrome.exe", r"Google\Chrome\User Data"),
                ("msedge.exe", r"Microsoft\Edge\User Data"),
                ("brave.exe", r"BraveSoftware\Brave-Browser\User Data"),
                ("vivaldi.exe", r"Vivaldi\User Data"),
            ] {
                if let Some(count) = chromium_extensions(&local.join(rel)) {
                    out.push(BrowserExtensions { browser_image: image, count });
                }
            }
        }
        if let Some(roaming) = roaming.as_deref().map(Path::new) {
            if let Some(count) = chromium_profile_extensions(&roaming.join(r"Opera Software\Opera Stable")) {
                out.push(BrowserExtensions { browser_image: "opera.exe", count });
            }
            if let Some(count) = firefox_extensions(&roaming.join(r"Mozilla\Firefox\Profiles")) {
                out.push(BrowserExtensions { browser_image: "firefox.exe", count });
            }
        }
        out
    }
}

fn wmi_err(e: &windows::core::Error, context: &'static str) -> SysError {
    SysError::Other { code: i64::from(e.code().0), context }
}

fn query_security_center() -> Result<Vec<AntivirusProduct>, SysError> {
    // SAFETY: standard WMI client sequence; every interface is released by Drop.
    unsafe {
        let locator: IWbemLocator =
            CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER).map_err(|e| wmi_err(&e, "WbemLocator"))?;
        let empty = BSTR::new();
        let services = locator
            .ConnectServer(&BSTR::from(r"ROOT\SecurityCenter2"), &empty, &empty, &empty, 0, &empty, None)
            // Server editions have no Security Center namespace.
            .map_err(|_| SysError::Unsupported)?;
        CoSetProxyBlanket(
            &services,
            RPC_C_AUTHN_WINNT,
            RPC_C_AUTHZ_NONE,
            PCWSTR::null(),
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        )
        .map_err(|e| wmi_err(&e, "CoSetProxyBlanket"))?;
        let rows = services
            .ExecQuery(
                &BSTR::from("WQL"),
                &BSTR::from("SELECT displayName, productState FROM AntiVirusProduct"),
                WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                None,
            )
            .map_err(|e| wmi_err(&e, "ExecQuery"))?;
        let mut out = Vec::new();
        loop {
            let mut objs: [Option<IWbemClassObject>; 1] = [None];
            let mut returned = 0u32;
            let hr = rows.Next(WBEM_INFINITE, &mut objs, &mut returned);
            if hr.is_err() || returned == 0 {
                break;
            }
            let Some(obj) = objs[0].take() else { break };
            let name = get_string(&obj, w!("displayName")).unwrap_or_default();
            let state = get_u32(&obj, w!("productState")).unwrap_or(0);
            if !name.is_empty() {
                out.push(AntivirusProduct::from_product_state(name, state));
            }
        }
        Ok(out)
    }
}

/// Reads a property into a VARIANT and clears it afterwards.
fn with_property<T>(obj: &IWbemClassObject, name: PCWSTR, f: impl FnOnce(&VARIANT) -> Option<T>) -> Option<T> {
    let mut v = VARIANT::default();
    // SAFETY: `v` is a valid VARIANT; it is cleared before returning.
    unsafe {
        obj.Get(name, 0, &mut v, None, None).ok()?;
        let out = f(&v);
        let _ = VariantClear(&mut v);
        out
    }
}

fn get_string(obj: &IWbemClassObject, name: PCWSTR) -> Option<String> {
    with_property(obj, name, |v| {
        // SAFETY: the discriminant `vt` is checked before reading the union member.
        unsafe {
            let inner = &v.Anonymous.Anonymous;
            (inner.vt == VT_BSTR).then(|| String::from_utf16_lossy(&inner.Anonymous.bstrVal))
        }
    })
}

fn get_u32(obj: &IWbemClassObject, name: PCWSTR) -> Option<u32> {
    with_property(obj, name, |v| {
        // SAFETY: the discriminant `vt` is checked before reading the union member.
        unsafe {
            let inner = &v.Anonymous.Anonymous;
            match inner.vt {
                VT_I4 => Some(inner.Anonymous.lVal as u32),
                VT_UI4 => Some(inner.Anonymous.ulVal),
                _ => None,
            }
        }
    })
}

/// Chromium keeps one folder per extension id under `<profile>\Extensions`.
/// Profiles are `Default` and `Profile N`. Unique ids across profiles are counted.
fn chromium_extensions(user_data: &Path) -> Option<usize> {
    let entries = std::fs::read_dir(user_data).ok()?;
    let mut ids = std::collections::BTreeSet::new();
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name == "Default" || name.starts_with("Profile ") {
            ids.extend(extension_ids(&e.path().join("Extensions")));
        }
    }
    Some(ids.len())
}

/// Opera stores its single profile directly in the data folder.
fn chromium_profile_extensions(profile: &Path) -> Option<usize> {
    profile.is_dir().then(|| extension_ids(&profile.join("Extensions")).len())
}

fn extension_ids(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        // Extension ids are 32 letters a-p; skips `Temp` and similar.
        .filter(|n| n.len() == 32 && n.bytes().all(|b| (b'a'..=b'p').contains(&b)))
        .collect()
}

/// Firefox: one `.xpi` per extension in `<profile>\extensions`.
fn firefox_extensions(profiles: &Path) -> Option<usize> {
    let entries = std::fs::read_dir(profiles).ok()?;
    let mut names = std::collections::BTreeSet::new();
    for p in entries.flatten() {
        if let Ok(files) = std::fs::read_dir(p.path().join("extensions")) {
            names.extend(
                files
                    .flatten()
                    .map(|f| f.file_name().to_string_lossy().into_owned())
                    .filter(|n| n.to_ascii_lowercase().ends_with(".xpi")),
            );
        }
    }
    Some(names.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Live, read-only WMI query. Client editions always have Security Center.
    #[test]
    fn security_center_is_readable() {
        let list = WindowsDiagnostics.antivirus_products().expect("SecurityCenter2");
        assert!(list.iter().all(|p| !p.name.is_empty()));
    }

    #[test]
    fn extension_counting_uses_ids_only() {
        let dir = std::env::temp_dir().join(format!("pcu-ext-test-{}", std::process::id()));
        let ext = dir.join(r"Default\Extensions");
        std::fs::create_dir_all(ext.join("aaaabbbbccccddddeeeeffffgggghhhh")).unwrap();
        std::fs::create_dir_all(ext.join("Temp")).unwrap();
        std::fs::create_dir_all(dir.join(r"Profile 1\Extensions\aaaabbbbccccddddeeeeffffgggghhhh")).unwrap();
        std::fs::create_dir_all(dir.join(r"Profile 1\Extensions\ppppoooonnnnmmmmllllkkkkjjjjiiii")).unwrap();
        let n = chromium_extensions(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(n, Some(2));
        assert_eq!(chromium_extensions(Path::new(r"C:\does\not\exist")), None);
    }
}
