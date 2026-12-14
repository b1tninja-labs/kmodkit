//! The one error type of the crate.

use core::fmt;

/// Why a read was refused. Hostile input produces one of these, never a panic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The input ends before the named structure does.
    Truncated(&'static str),
    /// The leading bytes are not the format's signature.
    BadMagic(&'static str),
    /// A field has a value the format does not allow, or fields disagree.
    Invalid(&'static str),
    /// A count or length from the input is above the crate's cap.
    TooLarge(&'static str),
    /// The input is well formed as far as it was read, but this crate does not read that variant.
    Unsupported(&'static str),
    /// A text line could not be parsed; the number is 1-based.
    BadLine(usize, &'static str),
    /// The caller's decompressor refused the input.
    Decompress(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated(w) => write!(f, "truncated {w}"),
            Self::BadMagic(w) => write!(f, "bad magic: {w}"),
            Self::Invalid(w) => write!(f, "invalid: {w}"),
            Self::TooLarge(w) => write!(f, "too large: {w}"),
            Self::Unsupported(w) => write!(f, "unsupported: {w}"),
            Self::BadLine(n, w) => write!(f, "line {n}: {w}"),
            Self::Decompress(w) => write!(f, "decompress: {w}"),
        }
    }
}

impl std::error::Error for Error {}

/// Result alias used across the crate.
pub type Result<T> = core::result::Result<T, Error>;
