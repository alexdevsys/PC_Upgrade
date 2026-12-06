//! Read-only registry helpers built on `RegGetValueW` (no key handles kept open).

use pcu_core::SysError;
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_SUCCESS, WIN32_ERROR,
};
use windows::Win32::System::Registry::{HKEY, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW};
use windows::core::PCWSTR;

pub(crate) fn map_win32(err: WIN32_ERROR, context: &'static str) -> SysError {
    match err {
        ERROR_ACCESS_DENIED => SysError::AccessDenied,
        ERROR_FILE_NOT_FOUND => SysError::NotFound,
        other => SysError::Other { code: i64::from(other.0), context },
    }
}

/// Reads a `REG_SZ` value (`REG_EXPAND_SZ` is not expanded on purpose).
pub(crate) fn read_string(root: HKEY, subkey: PCWSTR, value: PCWSTR) -> Result<String, SysError> {
    // Most values we read fit in 256 UTF-16 units; retry once with the exact size if not.
    let mut buf: Vec<u16> = vec![0; 256];
    for _ in 0..2 {
        let mut bytes = u32::try_from(buf.len() * 2).unwrap_or(u32::MAX);
        // SAFETY: `buf` is a live, writable buffer of `bytes` bytes; the
        // strings are valid NUL-terminated wide strings from `w!`.
        let rc = unsafe {
            RegGetValueW(root, subkey, value, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut bytes))
        };
        if rc == ERROR_SUCCESS {
            let units = (bytes as usize / 2).min(buf.len());
            let text = &buf[..units];
            let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
            return Ok(String::from_utf16_lossy(&text[..end]).trim().to_owned());
        }
        if rc != ERROR_MORE_DATA {
            return Err(map_win32(rc, "RegGetValueW"));
        }
        buf = vec![0; (bytes as usize).div_ceil(2) + 1];
    }
    Err(SysError::Other { code: i64::from(ERROR_MORE_DATA.0), context: "RegGetValueW" })
}

/// Reads a `REG_DWORD` value.
pub(crate) fn read_dword(root: HKEY, subkey: PCWSTR, value: PCWSTR) -> Result<u32, SysError> {
    let mut data: u32 = 0;
    let mut bytes = u32::try_from(size_of::<u32>()).unwrap_or(4);
    // SAFETY: `data` is a writable u32 and `bytes` holds its exact size.
    let rc = unsafe {
        RegGetValueW(root, subkey, value, RRF_RT_REG_DWORD, None, Some((&raw mut data).cast()), Some(&mut bytes))
    };
    if rc == ERROR_SUCCESS { Ok(data) } else { Err(map_win32(rc, "RegGetValueW")) }
}
