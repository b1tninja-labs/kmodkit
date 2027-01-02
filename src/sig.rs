//! The module signature trailer (`docs/facts-modules.md` §6). Parsed, never verified.

use crate::error::{Error, Result};

/// The 28 bytes that end a signed module (`~Module signature appended~` and a newline).
pub const MARKER: &[u8] = b"~Module signature appended~\n";
/// `sizeof(struct module_signature)`.
pub const INFO_LEN: usize = 12;
/// `id_type` of a PKCS#7 signature.
pub const ID_PKCS7: u8 = 2;

/// `struct module_signature`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct SigInfo {
    /// Public-key algorithm, 0 for PKCS#7.
    pub algo: u8,
    /// Digest algorithm, 0 for PKCS#7.
    pub hash: u8,
    /// Key identifier type: `PKEY_ID_PGP` 0, `PKEY_ID_X509` 1, `PKEY_ID_PKCS7` 2.
    pub id_type: u8,
    /// Length of the signer's name, 0 for PKCS#7.
    pub signer_len: u8,
    /// Length of the key identifier, 0 for PKCS#7.
    pub key_id_len: u8,
    /// The three pad bytes.
    pub pad: [u8; 3],
    /// Length of the signature data, big-endian on disk.
    pub sig_len: u32,
}

/// What `mod_check_sig` would object to in the information block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Violation {
    /// `id_type` is not PKCS#7 (the loader answers `ENOPKG`).
    NotPkcs7(u8),
    /// A field that must be 0 for PKCS#7 is not (`EBADMSG`).
    NonZeroParams,
}

impl SigInfo {
    /// The checks of `mod_check_sig` other than the length one, which [`find`] enforces.
    #[must_use]
    pub fn violations(&self) -> Vec<Violation> {
        let mut v = Vec::new();
        if self.id_type != ID_PKCS7 {
            v.push(Violation::NotPkcs7(self.id_type));
        }
        if self.algo != 0
            || self.hash != 0
            || self.signer_len != 0
            || self.key_id_len != 0
            || self.pad != [0; 3]
        {
            v.push(Violation::NonZeroParams);
        }
        v
    }
}

/// A located trailer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Signature<'a> {
    /// The information block.
    pub info: SigInfo,
    /// The signature data (`sig_len` bytes), a PKCS#7 message for a well-formed module.
    pub data: &'a [u8],
    /// The length of the signed bytes: everything before the signature data.
    pub signed_len: usize,
}

/// Looks for the trailer at the very end of `file`.
///
/// Returns `Ok(None)` when the file does not end with [`MARKER`], or is no longer than it. The layout is `[signed bytes][signature data][info
/// block][marker]`; the kernel rejects `sig_len >= len - 12` (counting the file without the marker), and so does this.
///
/// # Errors
///
/// [`Error::Truncated`] when the marker is present but no information block fits; [`Error::Invalid`] when `sig_len`
/// leaves no signed bytes.
pub fn find(file: &[u8]) -> Result<Option<Signature<'_>>> {
    // The loader looks for the marker only in a file longer than the marker (`info->len > markerlen`), so a file that
    // is nothing but the marker is an unsigned file, not a truncated signed one.
    if file.len() <= MARKER.len() {
        return Ok(None);
    }
    let body_len = file.len() - MARKER.len();
    if &file[body_len..] != MARKER {
        return Ok(None);
    }
    let body = &file[..body_len];
    if body.len() <= INFO_LEN {
        return Err(Error::Truncated("module signature information block"));
    }
    let at = body.len() - INFO_LEN;
    let b = &body[at..];
    let info = SigInfo {
        algo: b[0],
        hash: b[1],
        id_type: b[2],
        signer_len: b[3],
        key_id_len: b[4],
        pad: [b[5], b[6], b[7]],
        sig_len: u32::from_be_bytes([b[8], b[9], b[10], b[11]]),
    };
    let sig_len = usize::try_from(info.sig_len).map_err(|_| Error::Invalid("sig_len"))?;
    if sig_len >= at {
        return Err(Error::Invalid("sig_len leaves no signed bytes"));
    }
    let signed_len = at - sig_len;
    Ok(Some(Signature {
        info,
        data: &body[signed_len..at],
        signed_len,
    }))
}
