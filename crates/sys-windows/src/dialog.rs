//! Native "Save as" dialog for exporting reports. It only returns a path the
//! user chose; writing the file is the caller's job (user data, not system state).

use std::path::PathBuf;

use windows::Win32::UI::Controls::Dialogs::{
    GetSaveFileNameW, OFN_EXPLORER, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows::core::{PCWSTR, PWSTR};

/// Shows the dialog (blocking: call it from a worker thread). `None` if cancelled.
///
/// `filter_name` is the label of the only file type offered, `ext` has no dot.
pub fn save_file_dialog(title: &str, default_name: &str, filter_name: &str, ext: &str) -> Option<PathBuf> {
    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    // Filter: "Name\0*.ext\0\0".
    let filter: Vec<u16> = format!("{filter_name}\0*.{ext}\0\0").encode_utf16().collect();
    let title = wide(title);
    let def_ext = wide(ext);
    let mut file = [0u16; 32 * 1024];
    for (dst, src) in file.iter_mut().zip(default_name.encode_utf16().take(250)) {
        *dst = src;
    }
    let mut ofn = OPENFILENAMEW {
        lStructSize: u32::try_from(size_of::<OPENFILENAMEW>()).unwrap_or(0),
        lpstrFilter: PCWSTR(filter.as_ptr()),
        nFilterIndex: 1,
        lpstrFile: PWSTR(file.as_mut_ptr()),
        nMaxFile: file.len() as u32,
        lpstrTitle: PCWSTR(title.as_ptr()),
        lpstrDefExt: PCWSTR(def_ext.as_ptr()),
        Flags: OFN_EXPLORER | OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    // SAFETY: every pointer in `ofn` references a live, NUL-terminated buffer
    // that outlives the call; `lpstrFile` is writable for `nMaxFile` units.
    if !unsafe { GetSaveFileNameW(&mut ofn) }.as_bool() {
        return None;
    }
    let end = file.iter().position(|&c| c == 0).unwrap_or(file.len());
    Some(PathBuf::from(String::from_utf16_lossy(&file[..end])))
}
