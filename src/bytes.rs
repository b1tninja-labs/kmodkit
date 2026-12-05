//! Bounds-checked integer reads. Nothing here indexes a slice without checking the range first.

use crate::error::{Error, Result};

/// Byte order of an ELF file's own fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Endian {
    /// `ELFDATA2LSB`.
    Little,
    /// `ELFDATA2MSB`.
    Big,
}

/// `d[off..off + n]`, or [`Error::Truncated`] naming `what`.
pub(crate) fn slice<'a>(d: &'a [u8], off: u64, n: u64, what: &'static str) -> Result<&'a [u8]> {
    let end = off.checked_add(n).ok_or(Error::Truncated(what))?;
    let (off, end) = (usize::try_from(off), usize::try_from(end));
    match (off, end) {
        (Ok(o), Ok(e)) if e <= d.len() => Ok(&d[o..e]),
        _ => Err(Error::Truncated(what)),
    }
}

pub(crate) fn u16_e(d: &[u8], off: u64, e: Endian, what: &'static str) -> Result<u16> {
    let b: [u8; 2] = slice(d, off, 2, what)?
        .try_into()
        .map_err(|_| Error::Truncated(what))?;
    Ok(match e {
        Endian::Little => u16::from_le_bytes(b),
        Endian::Big => u16::from_be_bytes(b),
    })
}

pub(crate) fn u32_e(d: &[u8], off: u64, e: Endian, what: &'static str) -> Result<u32> {
    let b: [u8; 4] = slice(d, off, 4, what)?
        .try_into()
        .map_err(|_| Error::Truncated(what))?;
    Ok(match e {
        Endian::Little => u32::from_le_bytes(b),
        Endian::Big => u32::from_be_bytes(b),
    })
}

pub(crate) fn u64_e(d: &[u8], off: u64, e: Endian, what: &'static str) -> Result<u64> {
    let b: [u8; 8] = slice(d, off, 8, what)?
        .try_into()
        .map_err(|_| Error::Truncated(what))?;
    Ok(match e {
        Endian::Little => u64::from_le_bytes(b),
        Endian::Big => u64::from_be_bytes(b),
    })
}

/// The bytes before the first NUL, or all of `d` when there is none.
pub(crate) fn cstr(d: &[u8]) -> &[u8] {
    let end = d.iter().position(|&b| b == 0).unwrap_or(d.len());
    &d[..end]
}
