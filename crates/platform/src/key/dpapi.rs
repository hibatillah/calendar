//! Windows backend: `CryptProtectData` and `CryptUnprotectData` with the current-user scope (no
//! `CRYPTPROTECT_LOCAL_MACHINE` flag), an application entropy string and no UI.

use super::KEY_BYTES;
use std::{ffi::c_void, ptr, slice};
use windows::{
    Win32::{
        Foundation::{HLOCAL, LocalFree},
        Security::Cryptography::{
            BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom, CRYPT_INTEGER_BLOB,
            CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    },
    core::w,
};

/// Mixed into the protection so another program's DPAPI blobs are not accepted as ours.
const ENTROPY: &[u8] = b"brief-cache-key-v1";

pub struct Failed;

fn blob(bytes: &[u8]) -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(bytes.len()).unwrap_or(u32::MAX),
        pbData: bytes.as_ptr().cast_mut(),
    }
}

/// Copies the output blob and releases the buffer Windows allocated for it.
///
/// # Safety
/// `output` must hold a buffer returned by a successful DPAPI call that is not used afterwards.
unsafe fn take(output: CRYPT_INTEGER_BLOB) -> Vec<u8> {
    let bytes = if output.pbData.is_null() {
        Vec::new()
    } else {
        // SAFETY: DPAPI promises `cbData` valid bytes at `pbData`.
        unsafe { slice::from_raw_parts(output.pbData, output.cbData as usize) }.to_vec()
    };
    // SAFETY: the buffer was allocated with `LocalAlloc` by DPAPI and is released exactly once.
    unsafe {
        let _ = LocalFree(Some(HLOCAL(output.pbData.cast::<c_void>())));
    }

    bytes
}

pub fn protect(plain: &[u8]) -> Result<Vec<u8>, Failed> {
    let input = blob(plain);
    let entropy = blob(ENTROPY);
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: ptr::null_mut(),
    };
    // SAFETY: both input blobs point into slices that outlive the call; `output` is a valid out
    // parameter.
    let result = unsafe {
        CryptProtectData(
            &input,
            w!("Brief cache key"),
            Some(&entropy),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    result.map_err(|_| Failed)?;

    // SAFETY: the call succeeded, so `output` owns a DPAPI buffer.
    Ok(unsafe { take(output) })
}

pub fn unprotect(protected: &[u8]) -> Result<Vec<u8>, Failed> {
    let input = blob(protected);
    let entropy = blob(ENTROPY);
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: ptr::null_mut(),
    };
    // SAFETY: as in `protect`; no description string is requested.
    let result = unsafe {
        CryptUnprotectData(
            &input,
            None,
            Some(&entropy),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    result.map_err(|_| Failed)?;

    // SAFETY: the call succeeded, so `output` owns a DPAPI buffer.
    Ok(unsafe { take(output) })
}

pub fn random_bytes() -> Result<[u8; KEY_BYTES], Failed> {
    let mut bytes = [0_u8; KEY_BYTES];
    // SAFETY: the buffer is valid for its whole length; the system RNG needs no algorithm handle.
    let status = unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    if status.0 != 0 {
        return Err(Failed);
    }

    Ok(bytes)
}
