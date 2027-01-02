//! Import CRC tables: `__versions` and the extended `__version_ext_*` pair (`docs/facts-modules.md` §4).

use crate::bytes::{Endian, cstr, slice, u32_e, u64_e};
use crate::elf::Class;
use crate::error::{Error, Result};

/// `sizeof(struct modversion_info)`: `unsigned long crc; char name[64 - sizeof(unsigned long)]`.
pub const ENTRY_SIZE: usize = 64;
/// The most entries read from one table.
pub const MAX_VERSIONS: usize = 1 << 20;

/// One `__versions` entry: the CRC the module was built against for an imported symbol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct VersionEntry<'a> {
    /// The `crc` word as stored, widened to 64 bits (the kernel compares the whole `unsigned long`).
    pub crc_word: u64,
    /// The symbol name, up to the first NUL (or the whole field when it has none).
    pub name: &'a [u8],
    /// True when the name field holds no NUL.
    pub unterminated: bool,
}

impl<'a> VersionEntry<'a> {
    /// An entry for a name and CRC word that did not come from a parsed section.
    #[must_use]
    pub fn new(name: &'a [u8], crc_word: u64) -> Self {
        Self {
            crc_word,
            name,
            unterminated: false,
        }
    }

    /// The CRC when the word fits 32 bits (every well-formed entry).
    #[must_use]
    pub fn crc(&self) -> Option<u32> {
        u32::try_from(self.crc_word).ok()
    }
}

/// A parsed `__versions` section.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Versions<'a> {
    /// The entries, in file order.
    pub entries: Vec<VersionEntry<'a>>,
    /// Bytes after the last whole entry, which the loader's integer division ignores.
    pub trailing: usize,
}

impl<'a> Versions<'a> {
    /// Reads `sh_size / 64` entries. The `crc` word is 4 bytes on a 32-bit class and 8 on a 64-bit class, in the file's
    /// byte order; the name field is the rest of the 64 bytes.
    ///
    /// # Errors
    ///
    /// [`Error::TooLarge`] above [`MAX_VERSIONS`] entries.
    pub fn parse(section: &'a [u8], class: Class, endian: Endian) -> Result<Self> {
        let n = section.len() / ENTRY_SIZE;
        if n > MAX_VERSIONS {
            return Err(Error::TooLarge("__versions entries"));
        }
        let word = class.word();
        let mut entries = Vec::with_capacity(n);
        for i in 0..n {
            let at = (i * ENTRY_SIZE) as u64;
            let crc_word = match class {
                Class::Elf32 => u64::from(u32_e(section, at, endian, "modversion crc")?),
                Class::Elf64 => u64_e(section, at, endian, "modversion crc")?,
            };
            let field = slice(
                section,
                at + word as u64,
                (ENTRY_SIZE - word) as u64,
                "modversion name",
            )?;
            let name = cstr(field);
            entries.push(VersionEntry {
                crc_word,
                name,
                unterminated: name.len() == field.len(),
            });
        }
        Ok(Self {
            entries,
            trailing: section.len() % ENTRY_SIZE,
        })
    }

    /// The first entry named `name`: the loader stops at the first match.
    #[must_use]
    pub fn find(&self, name: &[u8]) -> Option<&VersionEntry<'a>> {
        self.entries.iter().find(|e| e.name == name)
    }
}

/// One extended entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct ExtVersion<'a> {
    /// The CRC.
    pub crc: u32,
    /// The symbol name.
    pub name: &'a [u8],
}

/// Pairs `__version_ext_crcs` (`u32[]`) with `__version_ext_names` (consecutive NUL-terminated strings).
///
/// The count is `crcs.len() / 4`; names beyond that count are ignored and fewer names than CRCs is an error, as in the
/// loader's validity check.
///
/// # Errors
///
/// [`Error::Invalid`] when there are more CRCs than names; [`Error::TooLarge`] above [`MAX_VERSIONS`].
pub fn parse_extended<'a>(
    crcs: &[u8],
    names: &'a [u8],
    endian: Endian,
) -> Result<Vec<ExtVersion<'a>>> {
    let n = crcs.len() / 4;
    if n > MAX_VERSIONS {
        return Err(Error::TooLarge("extended version entries"));
    }
    let mut out = Vec::with_capacity(n);
    let mut rest = names;
    for i in 0..n {
        let end = rest
            .iter()
            .position(|&b| b == 0)
            .ok_or(Error::Invalid("more extended version crcs than names"))?;
        let crc = u32_e(crcs, (i * 4) as u64, endian, "extended crc")?;
        out.push(ExtVersion {
            crc,
            name: &rest[..end],
        });
        rest = &rest[end + 1..];
    }
    Ok(out)
}
