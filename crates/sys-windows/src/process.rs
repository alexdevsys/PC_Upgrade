//! Process list with one `NtQuerySystemInformation(SystemProcessInformation)`
//! call per sample (ADR-014, WINDOWS_APIS §2), plus a cache of executable
//! identities resolved only for new processes.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use pcu_core::SysError;
use pcu_core::perf::{ImageInfo, RawProcess};
use windows::Wdk::System::SystemInformation::{NtQuerySystemInformation, SystemProcessInformation};
use windows::Win32::Foundation::{CloseHandle, NTSTATUS};
use windows::Win32::Storage::FileSystem::{
    FILE_VER_GET_NEUTRAL, GetFileVersionInfoExW, GetFileVersionInfoSizeExW, VerQueryValueW,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::core::{HSTRING, PWSTR};

const STATUS_INFO_LENGTH_MISMATCH: NTSTATUS = NTSTATUS(0xC000_0004_u32 as i32);

#[repr(C)]
#[derive(Clone, Copy)]
struct UnicodeString {
    length: u16,
    maximum_length: u16,
    buffer: *const u16,
}

/// Full `SYSTEM_PROCESS_INFORMATION` layout (the `windows` crate only exposes the
/// documented subset with reserved fields). Stable since Windows Vista.
#[repr(C)]
#[derive(Clone, Copy)]
struct SystemProcessInfo {
    next_entry_offset: u32,
    number_of_threads: u32,
    working_set_private_size: i64,
    hard_fault_count: u32,
    number_of_threads_high_watermark: u32,
    cycle_time: u64,
    create_time: i64,
    user_time: i64,
    kernel_time: i64,
    image_name: UnicodeString,
    base_priority: i32,
    unique_process_id: usize,
    inherited_from_unique_process_id: usize,
    handle_count: u32,
    session_id: u32,
    unique_process_key: usize,
    peak_virtual_size: usize,
    virtual_size: usize,
    page_fault_count: u32,
    peak_working_set_size: usize,
    working_set_size: usize,
    quota_peak_paged_pool_usage: usize,
    quota_paged_pool_usage: usize,
    quota_peak_non_paged_pool_usage: usize,
    quota_non_paged_pool_usage: usize,
    pagefile_usage: usize,
    peak_pagefile_usage: usize,
    private_page_count: usize,
    read_operation_count: i64,
    write_operation_count: i64,
    other_operation_count: i64,
    read_transfer_count: i64,
    write_transfer_count: i64,
    other_transfer_count: i64,
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<SystemProcessInfo>() == 0x100, "SYSTEM_PROCESS_INFORMATION is 256 bytes on x64");

/// Reads every process. Owns a reusable buffer and the identity caches.
#[derive(Debug, Default)]
pub(crate) struct ProcessReader {
    /// `u64` elements keep the buffer 8-byte aligned, as the records require.
    buf: Vec<u64>,
    /// `(pid, create_time)` → identity; `None` when the path could not be read.
    by_process: HashMap<(u32, u64), Option<Arc<ImageInfo>>>,
    /// Version resources are read once per executable path.
    by_path: HashMap<String, Arc<ImageInfo>>,
}

impl ProcessReader {
    pub(crate) fn read(&mut self) -> Result<Vec<RawProcess>, SysError> {
        let mut out = self.read_raw()?;
        self.attach_images(&mut out);
        Ok(out)
    }

    /// Every process without executable identities (cheap: one system call).
    pub(crate) fn read_raw(&mut self) -> Result<Vec<RawProcess>, SysError> {
        let len = self.query()?;
        let mut out = Vec::with_capacity(self.by_process.len().max(128));
        let base = self.buf.as_ptr().cast::<u8>();
        let mut offset = 0usize;
        loop {
            if offset + size_of::<SystemProcessInfo>() > len {
                break;
            }
            // SAFETY: the record lies inside the `len` bytes the kernel filled
            // (checked above); `read_unaligned` imposes no alignment requirement.
            let info = unsafe { std::ptr::read_unaligned(base.add(offset).cast::<SystemProcessInfo>()) };
            let name = self.image_name(&info, len);
            let pid = u32::try_from(info.unique_process_id).unwrap_or(u32::MAX);
            out.push(RawProcess {
                pid,
                parent_pid: u32::try_from(info.inherited_from_unique_process_id).unwrap_or(0),
                create_time: info.create_time.max(0) as u64,
                name,
                image: None,
                cpu_time: (info.kernel_time.max(0) + info.user_time.max(0)) as u64,
                working_set: info.working_set_size as u64,
                private_working_set: info.working_set_private_size.max(0) as u64,
                commit: info.pagefile_usage as u64,
                io_bytes: (info.read_transfer_count.max(0)
                    + info.write_transfer_count.max(0)
                    + info.other_transfer_count.max(0)) as u64,
                threads: info.number_of_threads,
                handles: info.handle_count,
            });
            if info.next_entry_offset == 0 {
                break;
            }
            offset += info.next_entry_offset as usize;
        }
        Ok(out)
    }

    /// Fills `buf`, growing it if needed. Returns the number of valid bytes.
    fn query(&mut self) -> Result<usize, SysError> {
        if self.buf.is_empty() {
            self.buf = vec![0; 512 * 1024 / 8];
        }
        for _ in 0..4 {
            let bytes = u32::try_from(self.buf.len() * 8).unwrap_or(u32::MAX);
            let mut needed = 0u32;
            // SAFETY: `buf` is writable for `bytes` bytes; `needed` is a valid out pointer.
            let status = unsafe {
                NtQuerySystemInformation(SystemProcessInformation, self.buf.as_mut_ptr().cast(), bytes, &mut needed)
            };
            if status.is_ok() {
                return Ok((needed as usize).min(self.buf.len() * 8));
            }
            if status != STATUS_INFO_LENGTH_MISMATCH {
                return Err(SysError::Other { code: i64::from(status.0), context: "NtQuerySystemInformation" });
            }
            // Processes may appear between calls: leave some headroom.
            let want = (needed as usize).max(self.buf.len() * 8) + 64 * 1024;
            self.buf = vec![0; want.div_ceil(8)];
        }
        Err(SysError::Other { code: i64::from(STATUS_INFO_LENGTH_MISMATCH.0), context: "NtQuerySystemInformation" })
    }

    fn image_name(&self, info: &SystemProcessInfo, len: usize) -> String {
        let s = info.image_name;
        if s.buffer.is_null() || s.length == 0 {
            return if info.unique_process_id == 0 { "System Idle Process".into() } else { String::new() };
        }
        // The string points inside our own buffer; refuse anything that does not.
        let start = self.buf.as_ptr() as usize;
        let ptr = s.buffer as usize;
        let units = usize::from(s.length) / 2;
        if ptr < start || ptr + units * 2 > start + len {
            return String::new();
        }
        // SAFETY: bounds checked against the filled part of `buf` just above.
        let slice = unsafe { std::slice::from_raw_parts(s.buffer, units) };
        String::from_utf16_lossy(slice)
    }

    /// Resolves executable identities for new processes only and prunes dead ones.
    fn attach_images(&mut self, procs: &mut [RawProcess]) {
        let alive: HashSet<(u32, u64)> = procs.iter().map(|p| (p.pid, p.create_time)).collect();
        self.by_process.retain(|k, _| alive.contains(k));
        for p in procs.iter_mut() {
            let key = (p.pid, p.create_time);
            if let Some(cached) = self.by_process.get(&key) {
                p.image = cached.clone();
                continue;
            }
            // PID 0 (idle) and 4 (System) have no executable to open.
            let image = if p.pid <= 4 { None } else { image_path(p.pid) }
                .map(|path| self.by_path.entry(path.clone()).or_insert_with(|| Arc::new(version_info(path))).clone());
            p.image = image.clone();
            self.by_process.insert(key, image);
        }
        // Bound the path cache: executables of long-gone processes are dropped.
        if self.by_path.len() > 4 * self.by_process.len().max(256) {
            let live: HashSet<&str> = self.by_process.values().flatten().map(|i| i.path.as_str()).collect();
            self.by_path.retain(|k, _| live.contains(k.as_str()));
        }
    }
}

fn image_path(pid: u32) -> Option<String> {
    // SAFETY: plain call; the handle is closed below.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    // SAFETY: `buf` is writable for `len` UTF-16 units; `handle` is valid.
    let ok = unsafe { QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len) };
    // SAFETY: `handle` came from OpenProcess and is closed exactly once.
    let _ = unsafe { CloseHandle(handle) };
    ok.ok()?;
    Some(String::from_utf16_lossy(&buf[..(len as usize).min(buf.len())]))
}

/// Reads `CompanyName` and `FileDescription` from the version resource.
fn version_info(path: String) -> ImageInfo {
    let mut info = ImageInfo { path, description: None, publisher: None };
    let wide = HSTRING::from(info.path.as_str());
    let mut ignored = 0u32;
    // SAFETY: `wide` is a valid NUL-terminated wide string.
    let size = unsafe { GetFileVersionInfoSizeExW(FILE_VER_GET_NEUTRAL, &wide, &mut ignored) };
    if size == 0 || size > 4 * 1024 * 1024 {
        return info;
    }
    let mut block = vec![0u8; size as usize];
    // SAFETY: `block` is writable for `size` bytes.
    if unsafe { GetFileVersionInfoExW(FILE_VER_GET_NEUTRAL, &wide, None, size, block.as_mut_ptr().cast()) }.is_err() {
        return info;
    }
    let lang = query(&block, "\\VarFileInfo\\Translation")
        .filter(|b| b.len() >= 4)
        .map(|b| (u16::from_le_bytes([b[0], b[1]]), u16::from_le_bytes([b[2], b[3]])));
    // Prefer the file's own language, then the common English/Unicode fallbacks.
    let mut candidates: Vec<(u16, u16)> = lang.into_iter().collect();
    candidates.extend([(0x0409, 0x04b0), (0x0409, 0x04e4), (0x0000, 0x04b0)]);
    let read = |field: &str| {
        candidates.iter().find_map(|(l, cp)| {
            let bytes = query(&block, &format!("\\StringFileInfo\\{l:04x}{cp:04x}\\{field}"))?;
            let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
            let end = units.iter().position(|&c| c == 0).unwrap_or(units.len());
            let text = String::from_utf16_lossy(&units[..end]).trim().to_owned();
            (!text.is_empty()).then_some(text)
        })
    };
    info.description = read("FileDescription");
    info.publisher = read("CompanyName");
    info
}

/// `VerQueryValueW` returning a copy of the bytes (strings: length is in UTF-16 units).
fn query(block: &[u8], sub: &str) -> Option<Vec<u8>> {
    let sub = HSTRING::from(sub);
    let mut ptr: *mut core::ffi::c_void = std::ptr::null_mut();
    let mut len = 0u32;
    // SAFETY: `block` holds a version resource filled by GetFileVersionInfoExW.
    let ok = unsafe { VerQueryValueW(block.as_ptr().cast(), &sub, &mut ptr, &mut len) }.as_bool();
    if !ok || ptr.is_null() || len == 0 {
        return None;
    }
    let start = block.as_ptr() as usize;
    let p = ptr as usize;
    // String values report UTF-16 units, binary values bytes: take the larger
    // reading but never beyond the block.
    let bytes = (len as usize * 2).min((start + block.len()).saturating_sub(p));
    if p < start || p >= start + block.len() {
        return None;
    }
    // SAFETY: `p..p+bytes` lies inside `block` (checked above).
    Some(unsafe { std::slice::from_raw_parts(p as *const u8, bytes) }.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Live, read-only: lists processes and finds this test process with its path.
    #[test]
    fn reads_live_processes_including_self() {
        let mut r = ProcessReader::default();
        let procs = r.read().expect("process list");
        assert!(procs.len() > 10, "only {} processes", procs.len());
        let me = std::process::id();
        let mine = procs.iter().find(|p| p.pid == me).expect("own process listed");
        let image = mine.image.as_ref().expect("own image path readable");
        assert!(image.path.to_ascii_lowercase().ends_with(".exe"));
        assert!(mine.working_set > 0 && mine.threads > 0);
        assert!(procs.iter().any(|p| p.pid == 4 && p.name == "System"));
        // Second read hits the cache and still works.
        assert!(r.read().unwrap().len() > 10);
    }

    #[test]
    fn version_info_of_a_system_binary() {
        let windir = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        let info = version_info(format!(r"{windir}\explorer.exe"));
        assert!(info.publisher.as_deref().unwrap_or("").contains("Microsoft"), "{info:?}");
        assert!(info.description.is_some());
    }
}
