//! API keys for widgets, kept in Windows Credential Manager (never in the web side's storage).
use windows::Win32::Foundation::{ERROR_NOT_FOUND, FILETIME};
use windows::Win32::Security::Credentials::{CRED_FLAGS, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW, CredWriteW};
use windows::core::{HSTRING, PWSTR};

fn target(key: &str) -> HSTRING {
    HSTRING::from(format!("Z LAG Dock:{key}"))
}

/// Store a secret (None or empty deletes it).
pub fn secret_set(key: String, value: Option<String>) -> Result<(), String> {
    crate::sources::ai::forget(&key); // secrets are named after the AI source that uses them
    let name = target(&key);
    let Some(value) = value.filter(|v| !v.is_empty()) else {
        return match unsafe { CredDeleteW(&name, CRED_TYPE_GENERIC, None) } {
            Err(e) if e.code() != ERROR_NOT_FOUND.to_hresult() => Err(e.message()),
            _ => Ok(()),
        };
    };
    // The blob is the raw UTF-8 bytes of the value.
    let mut blob = value.into_bytes();
    let cred = CREDENTIALW {
        Flags: CRED_FLAGS(0),
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(name.as_ptr() as *mut u16),
        Comment: PWSTR::null(),
        LastWritten: FILETIME::default(),
        CredentialBlobSize: blob.len() as u32,
        CredentialBlob: blob.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        AttributeCount: 0,
        Attributes: std::ptr::null_mut(),
        TargetAlias: PWSTR::null(),
        UserName: PWSTR::null(),
    };
    unsafe { CredWriteW(&cred, 0) }.map_err(|e| e.message())
}

/// Whether a secret is stored (its value never goes back to the UI).
pub fn secret_has(key: String) -> bool {
    secret_get(&key).is_some()
}

/// For the backends: read a secret.
pub fn secret_get(key: &str) -> Option<String> {
    cred_read(&format!("Z LAG Dock:{key}"))
}

/// Any generic credential by its full target name (another app's sign-in, e.g. Antigravity's).
pub(crate) fn cred_read(name: &str) -> Option<String> {
    cred_user(name).map(|c| c.1)
}

/// The same with its user name ("" if it has none).
pub(crate) fn cred_user(name: &str) -> Option<(String, String)> {
    let mut p: *mut CREDENTIALW = std::ptr::null_mut();
    unsafe { CredReadW(&HSTRING::from(name), CRED_TYPE_GENERIC, None, &mut p) }.ok()?;
    let c = unsafe { &*p };
    let bytes = if c.CredentialBlob.is_null() { &[][..] } else { unsafe { std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize) } };
    let s = String::from_utf8(bytes.to_vec()).ok();
    let user = if c.UserName.is_null() { String::new() } else { unsafe { c.UserName.to_string() }.unwrap_or_default() };
    unsafe { CredFree(p as *const _) };
    s.filter(|s| !s.is_empty()).map(|s| (user, s))
}
