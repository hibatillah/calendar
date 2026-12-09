//! Credential Manager backend: generic credentials persisted for the local machine user.

use super::VaultError;
use std::{
    ffi::OsStr,
    os::windows::ffi::OsStrExt,
    ptr, slice,
    sync::{Mutex, MutexGuard, PoisonError},
};
use windows::{
    Win32::Security::Credentials::{
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredEnumerateW,
        CredFree, CredReadW, CredWriteW,
    },
    core::{HRESULT, PCWSTR, PWSTR},
};

const ERROR_NOT_FOUND: u32 = 1168;

/// Credential Manager calls made from several threads at once can lose a write: the entry is saved
/// and reported as written, then reads as missing. One call at a time in this process avoids it.
static CREDENTIAL_STORE: Mutex<()> = Mutex::new(());

fn one_call_at_a_time() -> MutexGuard<'static, ()> {
    CREDENTIAL_STORE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

fn wide(value: &str) -> Vec<u16> {
    OsStr::new(value).encode_wide().chain([0]).collect()
}

pub fn write(target: &str, user: &str, blob: &[u8]) -> Result<(), VaultError> {
    let mut target = wide(target);
    let mut user = wide(user);
    let mut blob = blob.to_vec();
    let credential = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(target.as_mut_ptr()),
        CredentialBlobSize: u32::try_from(blob.len()).map_err(|_| VaultError)?,
        CredentialBlob: blob.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        UserName: PWSTR(user.as_mut_ptr()),
        ..Default::default()
    };
    let _only = one_call_at_a_time();
    // SAFETY: every pointer in `credential` points into a local that outlives the call.
    let result = unsafe { CredWriteW(&credential, 0) };

    result.map_err(|_| VaultError)
}

pub fn read(target: &str) -> Result<Option<Vec<u8>>, VaultError> {
    let target = wide(target);
    let mut found: *mut CREDENTIALW = ptr::null_mut();
    let _only = one_call_at_a_time();
    // SAFETY: `target` is NUL-terminated and `found` is a valid out pointer.
    let read = unsafe { CredReadW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, None, &mut found) };
    if let Err(error) = read {
        return if error.code() == HRESULT::from_win32(ERROR_NOT_FOUND) {
            Ok(None)
        } else {
            Err(VaultError)
        };
    }

    // SAFETY: on success `found` points to a credential whose blob is `CredentialBlobSize` bytes;
    // the copy is made before the buffer is released.
    let blob = unsafe {
        let credential = &*found;
        let blob = if credential.CredentialBlob.is_null() {
            Vec::new()
        } else {
            slice::from_raw_parts(
                credential.CredentialBlob,
                credential.CredentialBlobSize as usize,
            )
            .to_vec()
        };
        CredFree(found.cast());

        blob
    };

    Ok(Some(blob))
}

pub fn delete(target: &str) -> Result<(), VaultError> {
    let target = wide(target);
    let _only = one_call_at_a_time();
    // SAFETY: `target` is NUL-terminated.
    let result = unsafe { CredDeleteW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, None) };

    match result {
        Err(error) if error.code() != HRESULT::from_win32(ERROR_NOT_FOUND) => Err(VaultError),
        _ => Ok(()),
    }
}

/// Full target names that start with `prefix` (Credential Manager filters with a trailing `*`).
pub fn list(prefix: &str) -> Result<Vec<String>, VaultError> {
    let filter = wide(&format!("{prefix}*"));
    let (mut count, mut found): (u32, *mut *mut CREDENTIALW) = (0, ptr::null_mut());
    let _only = one_call_at_a_time();
    // SAFETY: `filter` is NUL-terminated; `count` and `found` are valid out pointers.
    let enumerated =
        unsafe { CredEnumerateW(PCWSTR(filter.as_ptr()), None, &mut count, &mut found) };
    if let Err(error) = enumerated {
        return if error.code() == HRESULT::from_win32(ERROR_NOT_FOUND) {
            Ok(Vec::new())
        } else {
            Err(VaultError)
        };
    }

    // SAFETY: on success `found` points to `count` credential pointers; every target name is read
    // before the whole array is released with one `CredFree`.
    let targets = unsafe {
        let credentials = slice::from_raw_parts(found, count as usize);
        let targets = credentials
            .iter()
            .filter_map(|credential| {
                let name = (**credential).TargetName;
                (!name.is_null()).then(|| name.to_string().ok()).flatten()
            })
            .collect();
        CredFree(found.cast());

        targets
    };

    Ok(targets)
}
