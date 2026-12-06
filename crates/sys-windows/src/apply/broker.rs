//! Elevated broker channel (ADR-005, ADR-012, ARCHITECTURE §7, WINDOWS_APIS §15).
//!
//! The unelevated app is the pipe *server*: it creates a pipe with a random
//! 128-bit name, `FILE_FLAG_FIRST_PIPE_INSTANCE`, `PIPE_REJECT_REMOTE_CLIENTS`
//! and a DACL for the current user only, then starts `pc_upgrade.exe --broker
//! <pipe> <pid>` with the `runas` verb (UAC). Both ends check each other's
//! PID; the broker also checks that its parent runs the same exe, connects
//! with `SECURITY_IDENTIFICATION` (the app cannot impersonate the elevated
//! token) and exits when the parent dies.

use std::io::{self, Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use pcu_core::SysError;
use pcu_core::broker::{BrokerClient, serve};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_CANCELLED, ERROR_PIPE_CONNECTED, GENERIC_READ, GENERIC_WRITE, HANDLE, HLOCAL,
    INVALID_HANDLE_VALUE, LocalFree, WAIT_OBJECT_0, WIN32_ERROR,
};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};
use windows::Win32::Security::{
    GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_NONE, FlushFileBuffers,
    OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT, WriteFile,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, GetNamedPipeServerProcessId, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, GetProcessId, INFINITE, OpenProcess, OpenProcessToken, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

use super::{LocalApplier, VERSION};

const PIPE_PREFIX: &str = r"\\.\pipe\pc_upgrade-";
/// How long the app waits for the user to answer UAC and the broker to connect.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(180);
const BUFFER: u32 = 64 * 1024;

/// An owned kernel handle, closed on drop.
#[derive(Debug)]
struct Owned(HANDLE);

// SAFETY: a kernel handle value can be used from any thread.
unsafe impl Send for Owned {}
// SAFETY: as above; the handles wrapped here are only waited on or closed.
unsafe impl Sync for Owned {}

impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: the handle is valid and closed exactly once.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

/// One end of the broker pipe (blocking, byte mode).
#[derive(Debug)]
pub(crate) struct PipeStream(Owned);

impl Read for PipeStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut n = 0u32;
        let len = buf.len().min(BUFFER as usize);
        // SAFETY: valid pipe handle; `buf[..len]` is writable; synchronous I/O.
        match unsafe { ReadFile(self.0.0, Some(&mut buf[..len]), Some(&mut n), None) } {
            Ok(()) => Ok(n as usize),
            // The other end closed: report a clean end of stream.
            Err(e) if WIN32_ERROR::from_error(&e).is_some_and(|w| w.0 == 109) => Ok(0),
            Err(e) => Err(io::Error::from_raw_os_error(e.code().0)),
        }
    }
}

impl Write for PipeStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut n = 0u32;
        let len = buf.len().min(BUFFER as usize);
        // SAFETY: valid pipe handle; `buf[..len]` is readable; synchronous I/O.
        unsafe { WriteFile(self.0.0, Some(&buf[..len]), Some(&mut n), None) }
            .map_err(|e| io::Error::from_raw_os_error(e.code().0))?;
        Ok(n as usize)
    }

    fn flush(&mut self) -> io::Result<()> {
        // SAFETY: valid pipe handle.
        unsafe { FlushFileBuffers(self.0.0) }.map_err(|e| io::Error::from_raw_os_error(e.code().0))
    }
}

fn os_err(e: &windows::core::Error, context: &'static str) -> SysError {
    SysError::Other { code: i64::from(e.code().0), context }
}

fn random_hex_128() -> Result<String, SysError> {
    let mut bytes = [0u8; 16];
    // SAFETY: `bytes` is a writable buffer; system-preferred RNG, no algorithm handle.
    let status = unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    if status.is_err() {
        return Err(SysError::Other { code: i64::from(status.0), context: "BCryptGenRandom" });
    }
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// SID of the current user, as `S-1-5-...`.
fn current_user_sid() -> Result<String, SysError> {
    let mut token = HANDLE::default();
    // SAFETY: query-only token of the current process.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }
        .map_err(|e| os_err(&e, "OpenProcessToken"))?;
    let token = Owned(token);
    let mut buf = vec![0u64; 64];
    let mut len = 0u32;
    // SAFETY: `buf` is 512 writable, aligned bytes.
    unsafe { GetTokenInformation(token.0, TokenUser, Some(buf.as_mut_ptr().cast()), 512, &mut len) }
        .map_err(|e| os_err(&e, "GetTokenInformation"))?;
    // SAFETY: on success `buf` starts with a TOKEN_USER whose SID points inside `buf`.
    let user = unsafe { &*buf.as_ptr().cast::<TOKEN_USER>() };
    let mut text = PWSTR::null();
    // SAFETY: valid SID; `text` receives a LocalAlloc'ed string freed below.
    unsafe { ConvertSidToStringSidW(user.User.Sid, &mut text) }.map_err(|e| os_err(&e, "ConvertSidToStringSidW"))?;
    // SAFETY: `text` is a valid NUL-terminated string.
    let sid = unsafe { text.to_string() }.unwrap_or_default();
    // SAFETY: frees the string allocated by the system exactly once.
    unsafe { LocalFree(Some(HLOCAL(text.0.cast()))) };
    if sid.is_empty() { Err(SysError::Other { code: 0, context: "user SID" }) } else { Ok(sid) }
}

/// Full path of the image of `process`.
fn image_path(process: HANDLE) -> Option<String> {
    let mut buf = vec![0u16; 32_768];
    let mut len = u32::try_from(buf.len()).unwrap_or(u32::MAX);
    // SAFETY: valid process handle with query-limited access; writable buffer of `len` units.
    unsafe { QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len) }.ok()?;
    Some(String::from_utf16_lossy(&buf[..len as usize]))
}

fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
    s.encode_wide().chain([0]).collect()
}

/// App side: creates the pipe, starts the broker through UAC and connects.
pub(crate) fn launch() -> Result<BrokerClient<PipeStream>, SysError> {
    let name = format!("{PIPE_PREFIX}{}", random_hex_128()?);
    // Generic all for the current user only; protected DACL (no inherited ACEs).
    let sddl = HSTRING::from(format!("D:P(A;;GA;;;{})", current_user_sid()?));
    let mut sd = PSECURITY_DESCRIPTOR::default();
    // SAFETY: valid SDDL string; `sd` receives a LocalAlloc'ed descriptor freed below.
    unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(&sddl, SDDL_REVISION_1, &mut sd, None) }
        .map_err(|e| os_err(&e, "ConvertStringSecurityDescriptorToSecurityDescriptorW"))?;
    let sa = SECURITY_ATTRIBUTES {
        nLength: u32::try_from(size_of::<SECURITY_ATTRIBUTES>()).unwrap_or(0),
        lpSecurityDescriptor: sd.0,
        bInheritHandle: false.into(),
    };
    // SAFETY: valid name and security attributes; one instance; blocking byte mode.
    let pipe = unsafe {
        CreateNamedPipeW(
            &HSTRING::from(name.as_str()),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            BUFFER,
            BUFFER,
            0,
            Some(&raw const sa),
        )
    };
    // SAFETY: frees the descriptor allocated above; the pipe keeps its own copy.
    unsafe { LocalFree(Some(HLOCAL(sd.0))) };
    if pipe == INVALID_HANDLE_VALUE {
        return Err(SysError::Other { code: -1, context: "CreateNamedPipeW" });
    }
    let pipe = Owned(pipe);

    let exe = std::env::current_exe().map_err(|_| SysError::NotFound)?;
    // SAFETY: plain call.
    let pid = unsafe { GetCurrentProcessId() };
    let file = wide(exe.as_os_str());
    let params = wide(std::ffi::OsStr::new(&format!("--broker {name} {pid}")));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: u32::try_from(size_of::<SHELLEXECUTEINFOW>()).unwrap_or(0),
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: `info` and the strings it points to live for the call.
    if let Err(e) = unsafe { ShellExecuteExW(&raw mut info) } {
        return Err(if WIN32_ERROR::from_error(&e) == Some(ERROR_CANCELLED) {
            SysError::Cancelled // The user said "No" to UAC.
        } else {
            os_err(&e, "ShellExecuteExW")
        });
    }
    let process = Arc::new(Owned(info.hProcess));
    // SAFETY: valid process handle returned by ShellExecuteExW.
    let broker_pid = unsafe { GetProcessId(process.0) };

    // ConnectNamedPipe blocks until a client connects. If the broker dies or
    // never connects, a watchdog connects to the pipe itself to unblock it;
    // the PID check below then rejects that connection.
    let connected = Arc::new(AtomicBool::new(false));
    let watchdog = {
        let (connected, process, name) = (connected.clone(), process.clone(), name.clone());
        std::thread::Builder::new()
            .name("pcu-broker-watchdog".into())
            .spawn(move || {
                let ms = u32::try_from(CONNECT_TIMEOUT.as_millis()).unwrap_or(u32::MAX);
                // SAFETY: valid process handle kept alive by the Arc.
                let _ = unsafe { WaitForSingleObject(process.0, ms) };
                if !connected.load(Ordering::Acquire) {
                    // SAFETY: opens our own pipe as a client only to wake ConnectNamedPipe.
                    let h = unsafe {
                        CreateFileW(
                            &HSTRING::from(name.as_str()),
                            (GENERIC_READ | GENERIC_WRITE).0,
                            FILE_SHARE_NONE,
                            None,
                            OPEN_EXISTING,
                            FILE_FLAGS_AND_ATTRIBUTES(0),
                            None,
                        )
                    };
                    drop(h.map(Owned));
                }
            })
            .ok()
    };
    // SAFETY: valid pipe handle; synchronous connect.
    let rc = unsafe { ConnectNamedPipe(pipe.0, None) };
    connected.store(true, Ordering::Release);
    if let Err(e) = rc
        && WIN32_ERROR::from_error(&e) != Some(ERROR_PIPE_CONNECTED)
    {
        return Err(os_err(&e, "ConnectNamedPipe"));
    }
    let mut client_pid = 0u32;
    // SAFETY: connected pipe handle; valid out pointer.
    unsafe { GetNamedPipeClientProcessId(pipe.0, &mut client_pid) }
        .map_err(|e| os_err(&e, "GetNamedPipeClientProcessId"))?;
    if client_pid != broker_pid || broker_pid == 0 {
        return Err(SysError::Cancelled);
    }
    drop(watchdog); // Detached: it ends when the broker process does.
    BrokerClient::connect(PipeStream(pipe), VERSION)
}

/// `\\.\pipe\pc_upgrade-` followed by exactly 32 lower-case hex digits.
fn valid_pipe_name(name: &str) -> bool {
    name.strip_prefix(PIPE_PREFIX)
        .is_some_and(|h| h.len() == 32 && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

/// Broker side (`pc_upgrade.exe --broker <pipe> <pid>`, elevated). Returns the
/// process exit code. Serves requests until the app closes the pipe; exits
/// at once if the app dies.
pub fn run_broker(pipe: &str, parent_pid: &str) -> i32 {
    match broker_main(pipe, parent_pid) {
        Ok(()) => 0,
        Err(_) => 1,
    }
}

fn broker_main(pipe: &str, parent_pid: &str) -> Result<(), SysError> {
    if !valid_pipe_name(pipe) {
        return Err(SysError::Invalid("pipe name"));
    }
    let parent_pid: u32 = parent_pid.parse().map_err(|_| SysError::Invalid("parent pid"))?;
    // SAFETY: plain open with query + synchronize rights; closed by `Owned`.
    let parent = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, false, parent_pid) }
        .map(Owned)
        .map_err(|e| os_err(&e, "OpenProcess"))?;
    let me = std::env::current_exe().map_err(|_| SysError::NotFound)?;
    let parent_image = image_path(parent.0).ok_or(SysError::AccessDenied)?;
    if !parent_image.eq_ignore_ascii_case(&me.to_string_lossy()) {
        return Err(SysError::Invalid("parent is not this program"));
    }
    // SAFETY: opens the app's pipe; identification-only impersonation level.
    let handle = unsafe {
        CreateFileW(
            &HSTRING::from(pipe),
            (GENERIC_READ | GENERIC_WRITE).0,
            FILE_SHARE_NONE,
            None,
            OPEN_EXISTING,
            SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
            None,
        )
    }
    .map(Owned)
    .map_err(|e| os_err(&e, "CreateFileW"))?;
    let mut server_pid = 0u32;
    // SAFETY: connected pipe handle; valid out pointer.
    unsafe { GetNamedPipeServerProcessId(handle.0, &mut server_pid) }
        .map_err(|e| os_err(&e, "GetNamedPipeServerProcessId"))?;
    if server_pid != parent_pid {
        return Err(SysError::Invalid("pipe server is not the parent"));
    }
    // The broker never outlives the app.
    std::thread::Builder::new()
        .name("pcu-parent-watch".into())
        .spawn(move || {
            let parent = parent; // Move the whole owner in, not just its handle.
            // SAFETY: valid process handle opened with SYNCHRONIZE, owned by this thread.
            if unsafe { WaitForSingleObject(parent.0, INFINITE) } == WAIT_OBJECT_0 {
                std::process::exit(0);
            }
        })
        .map_err(|_| SysError::Other { code: 0, context: "spawn" })?;
    let mut stream = PipeStream(handle);
    serve(&mut stream, &LocalApplier, VERSION).map_err(|_| SysError::Other { code: 0, context: "broker session" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pipe_names_are_strict() {
        assert!(valid_pipe_name(r"\\.\pipe\pc_upgrade-0123456789abcdef0123456789abcdef"));
        for bad in [
            r"\\.\pipe\pc_upgrade-0123456789ABCDEF0123456789abcdef",
            r"\\.\pipe\pc_upgrade-0123",
            r"\\server\pipe\pc_upgrade-0123456789abcdef0123456789abcdef",
            r"\\.\pipe\other-0123456789abcdef0123456789abcdef",
        ] {
            assert!(!valid_pipe_name(bad), "{bad}");
        }
    }

    #[test]
    fn random_names_differ() {
        let (a, b) = (random_hex_128().unwrap(), random_hex_128().unwrap());
        assert_ne!(a, b);
        assert!(valid_pipe_name(&format!("{PIPE_PREFIX}{a}")));
    }
}
