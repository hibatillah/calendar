//! Stand-in used off Windows: no protection, only a marker, so development builds and tests run.

use super::KEY_BYTES;
use std::{fs::File, io::Read};

const MARKER: &[u8] = b"PORTABLE-UNPROTECTED:";

pub struct Failed;

pub fn protect(plain: &[u8]) -> Result<Vec<u8>, Failed> {
    Ok([MARKER, plain].concat())
}

pub fn unprotect(protected: &[u8]) -> Result<Vec<u8>, Failed> {
    protected
        .strip_prefix(MARKER)
        .map(<[u8]>::to_vec)
        .ok_or(Failed)
}

pub fn random_bytes() -> Result<[u8; KEY_BYTES], Failed> {
    let mut bytes = [0_u8; KEY_BYTES];
    File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut bytes))
        .map_err(|_| Failed)?;

    Ok(bytes)
}
