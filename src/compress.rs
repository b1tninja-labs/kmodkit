//! Compressed modules (`.ko.gz`, `.ko.xz`, `.ko.zst`): identification and a seam for the caller's decompressor.

use std::borrow::Cow;

use crate::error::{Error, Result};

/// The compression a module file uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Compression {
    /// gzip, `.ko.gz`.
    Gzip,
    /// xz, `.ko.xz`.
    Xz,
    /// Zstandard, `.ko.zst`.
    Zstd,
}

impl Compression {
    /// Identifies the format from the leading bytes (the signatures kmod tests): gzip `1F 8B`, xz `FD 37 7A 58 5A 00`,
    /// zstd `28 B5 2F FD`. An ELF file and anything else give `None`.
    #[must_use]
    pub fn sniff(data: &[u8]) -> Option<Self> {
        if data.starts_with(&[0x28, 0xB5, 0x2F, 0xFD]) {
            Some(Self::Zstd)
        } else if data.starts_with(&[0xFD, b'7', b'z', b'X', b'Z', 0]) {
            Some(Self::Xz)
        } else if data.starts_with(&[0x1F, 0x8B]) {
            Some(Self::Gzip)
        } else {
            None
        }
    }

    /// The format a file name's suffix implies (`.gz`, `.xz`, `.zst`, the `suffix-` values of `Makefile.modinst`).
    #[must_use]
    #[allow(clippy::case_sensitive_file_extension_comparisons)] // the installed suffixes are exactly these lower-case strings
    pub fn from_suffix(path: &str) -> Option<Self> {
        if path.ends_with(".gz") {
            Some(Self::Gzip)
        } else if path.ends_with(".xz") {
            Some(Self::Xz)
        } else if path.ends_with(".zst") {
            Some(Self::Zstd)
        } else {
            None
        }
    }
}

/// A decompressor the caller supplies; this crate ships none.
pub trait Decompressor {
    /// Decompresses `input`, which is in `format`. An implementation should stop at `max_output` bytes and fail.
    ///
    /// # Errors
    ///
    /// Any [`Error`], usually [`Error::Decompress`].
    fn decompress(&self, format: Compression, input: &[u8], max_output: usize) -> Result<Vec<u8>>;
}

/// Returns the module's ELF bytes: borrowed when `data` is not compressed, otherwise what `d` produces (checked
/// against `max_output` again here, so a careless decompressor cannot hand back more).
///
/// # Errors
///
/// The decompressor's error, or [`Error::TooLarge`] when its output is above `max_output`.
pub fn plain_module<'a>(
    data: &'a [u8],
    d: &dyn Decompressor,
    max_output: usize,
) -> Result<Cow<'a, [u8]>> {
    match Compression::sniff(data) {
        None => Ok(Cow::Borrowed(data)),
        Some(f) => {
            let out = d.decompress(f, data, max_output)?;
            if out.len() > max_output {
                return Err(Error::TooLarge("decompressed module"));
            }
            Ok(Cow::Owned(out))
        }
    }
}
