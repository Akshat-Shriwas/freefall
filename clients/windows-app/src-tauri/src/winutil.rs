//! The Windows pieces the app adds to the client: Credential Manager for API
//! keys and the "is that window running as administrator?" check.

use freefall_app_logic::providers::credential_target;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::Credentials::{
    CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW, CredWriteW,
};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
use windows::core::{PCWSTR, PWSTR};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Save a key under `Freefall/<vendor>`. Credential Manager encrypts it for
/// this Windows account (DPAPI); the app never writes a key to a file.
pub fn set_key(vendor: &str, key: &str) -> Result<(), String> {
    let key = key.trim();
    if key.is_empty() {
        return Err("the key is empty".into());
    }
    let mut target = wide(&credential_target(vendor));
    let mut user = wide("freefall");
    let mut blob = key.as_bytes().to_vec();
    let cred = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(target.as_mut_ptr()),
        UserName: PWSTR(user.as_mut_ptr()),
        CredentialBlobSize: blob.len() as u32,
        CredentialBlob: blob.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    };
    // SAFETY: `cred` points at buffers that live until the call returns.
    let r = unsafe { CredWriteW(&cred, 0) }.map_err(|e| format!("Credential Manager: {e}"));
    blob.fill(0);
    r
}

pub fn get_key(vendor: &str) -> Option<String> {
    let target = wide(&credential_target(vendor));
    let mut out: *mut CREDENTIALW = std::ptr::null_mut();
    // SAFETY: `out` receives a buffer that is read, then freed with CredFree.
    unsafe {
        CredReadW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, None, &mut out).ok()?;
        let c = &*out;
        let bytes = std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize);
        let key = String::from_utf8(bytes.to_vec()).ok();
        CredFree(out as *const _);
        key
    }
}

pub fn delete_key(vendor: &str) -> Result<(), String> {
    let target = wide(&credential_target(vendor));
    // SAFETY: plain call with a NUL-terminated name.
    unsafe { CredDeleteW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, None) }
        .map_err(|e| format!("Credential Manager: {e}"))
}

fn token_elevated(token: HANDLE) -> bool {
    let mut e = TOKEN_ELEVATION::default();
    let mut len = 0u32;
    // SAFETY: `e` is the size the call is told.
    unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut e as *mut _ as *mut _),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        )
    }
    .is_ok()
        && e.TokenIsElevated != 0
}

/// Is Freefall itself running as administrator?
pub fn self_elevated() -> bool {
    let mut token = HANDLE::default();
    // SAFETY: the pseudo-handle of this process needs no close; the token does.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let r = token_elevated(token);
        let _ = CloseHandle(token);
        r
    }
}

/// Is the window in front running as administrator? Windows (UIPI) refuses
/// clicks and keys from a normal process to such a window, and Esc twice does
/// not reach Freefall while it has focus, so the person is told first.
pub fn foreground_elevated() -> bool {
    // SAFETY: handles are closed before returning.
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            // Cannot even be opened: it is more privileged than this process.
            return true;
        };
        let mut token = HANDLE::default();
        let r = OpenProcessToken(process, TOKEN_QUERY, &mut token).is_ok() && {
            let e = token_elevated(token);
            let _ = CloseHandle(token);
            e
        };
        let _ = CloseHandle(process);
        r
    }
}
