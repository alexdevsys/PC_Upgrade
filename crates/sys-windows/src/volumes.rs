//! Volumes and their medium (WINDOWS_APIS §11). Read-only, no admin: the
//! volume is opened with access 0, which only allows property queries.

use pcu_core::SysError;
use pcu_core::disk::{MediaKind, Volume, VolumeSource};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{
    BusTypeNvme, BusTypeSata, CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE,
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDriveStringsW, GetVolumeInformationW, OPEN_EXISTING,
    STORAGE_BUS_TYPE,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{
    DEVICE_SEEK_PENALTY_DESCRIPTOR, IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery, STORAGE_DEVICE_DESCRIPTOR,
    STORAGE_PROPERTY_ID, STORAGE_PROPERTY_QUERY, StorageDeviceProperty, StorageDeviceSeekPenaltyProperty,
};
use windows::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
use windows::Win32::System::WindowsProgramming::{DRIVE_FIXED, DRIVE_RAMDISK, DRIVE_REMOTE, DRIVE_REMOVABLE};
use windows::core::PCWSTR;

#[derive(Debug, Default, Clone, Copy)]
pub struct WindowsVolumes;

impl VolumeSource for WindowsVolumes {
    fn volumes(&self) -> Result<Vec<Volume>, SysError> {
        let mut buf = [0u16; 512];
        // SAFETY: `buf` is a writable slice; the call writes at most its length.
        let n = unsafe { GetLogicalDriveStringsW(Some(&mut buf)) } as usize;
        if n == 0 || n > buf.len() {
            return Err(SysError::Other { code: 0, context: "GetLogicalDriveStringsW" });
        }
        let system_letter = system_drive_letter();
        let mut out = Vec::new();
        for root in buf[..n].split(|&c| c == 0).filter(|r| !r.is_empty()) {
            if let Some(v) = read_volume(root, system_letter) {
                out.push(v);
            }
        }
        Ok(out)
    }

    fn game_libraries(&self, volumes: &[Volume]) -> Vec<String> {
        volumes
            .iter()
            .filter(|v| pcu_core::disk::holds_local_data(v))
            .flat_map(|v| pcu_core::disk::GAME_LIBRARY_CANDIDATES.iter().map(move |c| format!("{}{c}", v.root)))
            .filter(|p| std::path::Path::new(p).is_dir())
            .collect()
    }
}

fn wide_z(units: &[u16]) -> Vec<u16> {
    units.iter().copied().chain(std::iter::once(0)).collect()
}

fn system_drive_letter() -> Option<char> {
    let mut buf = [0u16; 260];
    // SAFETY: `buf` is a writable slice of its declared length.
    let n = unsafe { GetSystemWindowsDirectoryW(Some(&mut buf)) } as usize;
    char::from_u32(u32::from(*buf.get(..n)?.first()?)).map(|c| c.to_ascii_uppercase())
}

fn read_volume(root: &[u16], system_letter: Option<char>) -> Option<Volume> {
    let root_z = wide_z(root);
    let root_str = String::from_utf16_lossy(root);
    let letter = root_str.chars().next()?.to_ascii_uppercase();
    // SAFETY: `root_z` is a NUL-terminated wide string that outlives the call.
    let drive_type = unsafe { GetDriveTypeW(PCWSTR(root_z.as_ptr())) };
    let media = match drive_type {
        DRIVE_FIXED => query_media(letter),
        DRIVE_REMOVABLE => MediaKind::Removable,
        DRIVE_REMOTE => MediaKind::Network,
        DRIVE_RAMDISK => MediaKind::Unknown,
        // CD/DVD and invalid roots are not worth scanning.
        _ => return None,
    };
    let (mut total, mut free) = (0u64, 0u64);
    // SAFETY: valid NUL-terminated root and writable u64 outputs. Fails for an
    // empty card reader, which is then skipped.
    unsafe { GetDiskFreeSpaceExW(PCWSTR(root_z.as_ptr()), None, Some(&mut total), Some(&mut free)) }.ok()?;
    let mut label = [0u16; 261];
    let mut fs = [0u16; 64];
    // SAFETY: writable slices of their declared length; optional outputs omitted.
    let info =
        unsafe { GetVolumeInformationW(PCWSTR(root_z.as_ptr()), Some(&mut label), None, None, None, Some(&mut fs)) };
    let text = |b: &[u16]| {
        let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
        String::from_utf16_lossy(&b[..end])
    };
    let (label, file_system) = if info.is_ok() { (text(&label), text(&fs)) } else { (String::new(), String::new()) };
    Some(Volume {
        root: root_str,
        label,
        file_system,
        total_bytes: total,
        free_bytes: free,
        media,
        system: system_letter == Some(letter),
    })
}

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle was returned by a successful CreateFileW and is closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// HDD vs SSD by seek penalty, then SATA vs NVMe by bus type.
fn query_media(letter: char) -> MediaKind {
    let path: Vec<u16> = format!(r"\\.\{letter}:").encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: NUL-terminated path; access 0 = attribute/IOCTL queries only.
    let handle = unsafe {
        CreateFileW(
            PCWSTR(path.as_ptr()),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
    };
    let Ok(handle) = handle else { return MediaKind::Unknown };
    let handle = Handle(handle);

    let mut seek = DEVICE_SEEK_PENALTY_DESCRIPTOR::default();
    if !query(
        &handle,
        StorageDeviceSeekPenaltyProperty,
        (&raw mut seek).cast(),
        size_of_u32::<DEVICE_SEEK_PENALTY_DESCRIPTOR>(),
    ) {
        return MediaKind::Unknown;
    }
    if seek.IncursSeekPenalty != 0 {
        return MediaKind::Hdd;
    }
    // The descriptor is followed by vendor/product strings: give it room.
    let mut buf = [0u64; 128];
    let len = u32::try_from(size_of_val(&buf)).unwrap_or(1024);
    if !query(&handle, StorageDeviceProperty, buf.as_mut_ptr().cast(), len) {
        return MediaKind::OtherSsd;
    }
    // SAFETY: the buffer is 8-byte aligned, larger than the descriptor and was
    // filled by the driver.
    let desc: STORAGE_DEVICE_DESCRIPTOR = unsafe { std::ptr::read(buf.as_ptr().cast()) };
    match desc.BusType {
        b if b == BusTypeNvme => MediaKind::NvmeSsd,
        b if b == BusTypeSata => MediaKind::SataSsd,
        STORAGE_BUS_TYPE(_) => MediaKind::OtherSsd,
    }
}

fn size_of_u32<T>() -> u32 {
    u32::try_from(size_of::<T>()).unwrap_or(0)
}

fn query(handle: &Handle, property: STORAGE_PROPERTY_ID, out: *mut core::ffi::c_void, out_len: u32) -> bool {
    let q = STORAGE_PROPERTY_QUERY { PropertyId: property, QueryType: PropertyStandardQuery, ..Default::default() };
    let mut returned = 0u32;
    // SAFETY: `q` is a valid input of its size; `out` points to `out_len` writable bytes.
    unsafe {
        DeviceIoControl(
            handle.0,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some((&raw const q).cast()),
            size_of_u32::<STORAGE_PROPERTY_QUERY>(),
            Some(out),
            out_len,
            Some(&mut returned),
            None,
        )
    }
    .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_volume_is_listed() {
        let vols = WindowsVolumes.volumes().unwrap();
        let sys = vols.iter().find(|v| v.system).expect("system volume");
        assert!(sys.total_bytes > 0 && sys.free_bytes <= sys.total_bytes);
        assert!(sys.root.ends_with(":\\"));
        println!("{vols:#?}");
    }
}
