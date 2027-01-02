//! The part of an ELF relocatable file a module reader needs: header, section headers, names, section bytes.
//!
//! Layouts are the derived offsets of `elfreader`'s facts E2 (gABI figures), E6 (the count escapes), E7 (`e_ident`),
//! E9 and E10 (section header and types), E12 (header 0) and E17 (string tables); see `docs/sources.md`.

use std::sync::OnceLock;

use crate::bytes::{Endian, cstr, slice, u16_e, u32_e, u64_e};
use crate::error::{Error, Result};

/// The most section headers read from one file. The loader has no stated limit; this is the crate's.
pub const MAX_SECTIONS: u64 = 65_536;

/// `SHT_NOBITS`.
const SHT_NOBITS: u32 = 8;
/// `ET_REL`.
pub const ET_REL: u16 = 1;
/// `SHN_LORESERVE`, where the count escapes begin.
const SHN_LORESERVE: u16 = 0xff00;
/// `SHN_XINDEX`.
const SHN_XINDEX: u16 = 0xffff;

/// `EI_CLASS`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    /// `ELFCLASS32`: `unsigned long` is 4 bytes.
    Elf32,
    /// `ELFCLASS64`: `unsigned long` is 8 bytes.
    Elf64,
}

impl Class {
    /// The size of the target's `unsigned long`, which sizes the `crc` word of a `__versions` entry.
    #[must_use]
    pub const fn word(self) -> usize {
        match self {
            Self::Elf32 => 4,
            Self::Elf64 => 8,
        }
    }
}

/// One section header, fields widened to 64 bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct SectionHeader {
    /// `sh_name`, an index into the section-name string table.
    pub name: u32,
    /// `sh_type`.
    pub kind: u32,
    /// `sh_flags`.
    pub flags: u64,
    /// `sh_offset`.
    pub offset: u64,
    /// `sh_size`.
    pub size: u64,
    /// `sh_link`.
    pub link: u32,
    /// `sh_info`.
    pub info: u32,
}

/// A parsed ELF file: the header fields and every section header, over the caller's bytes.
#[derive(Debug, Clone)]
pub struct Elf<'a> {
    data: &'a [u8],
    /// Class from `EI_CLASS`.
    pub class: Class,
    /// Byte order from `EI_DATA`.
    pub endian: Endian,
    /// `e_type`.
    pub file_type: u16,
    /// `e_machine`.
    pub machine: u16,
    sections: Vec<SectionHeader>,
    shstrndx: usize,
    /// `(sh_name, end of that name in the name table)` for this file's headers, sorted; filled on first use.
    name_ends: OnceLock<Vec<(u32, usize)>>,
}

/// Where each name starting at an offset of `starts` ends in `table`: at the next NUL, or at the table's end. `starts`
/// is sorted; offsets beyond the table are left out. Names that share a NUL share one scan, so the whole pass reads each
/// byte of the table at most once.
fn name_ends(table: &[u8], starts: &[u32]) -> Vec<(u32, usize)> {
    let mut out = Vec::with_capacity(starts.len());
    let mut end = None;
    for &start in starts {
        let Some(from) = usize::try_from(start).ok().filter(|&f| f <= table.len()) else {
            break;
        };
        let to = match end {
            Some(e) if e >= from => e,
            _ => from + cstr(&table[from..]).len(),
        };
        end = Some(to);
        out.push((start, to));
    }
    out
}

impl<'a> Elf<'a> {
    /// Reads the header and the section header table.
    ///
    /// # Errors
    ///
    /// [`Error::BadMagic`] unless the bytes start `7f E L F` with a valid class and byte order; [`Error::Truncated`]
    /// when a table does not fit the file; [`Error::TooLarge`] above [`MAX_SECTIONS`].
    pub fn parse(data: &'a [u8]) -> Result<Self> {
        let ident = slice(data, 0, 16, "ELF identification")?;
        if ident[..4] != [0x7f, b'E', b'L', b'F'] {
            return Err(Error::BadMagic("ELF"));
        }
        let class = match ident[4] {
            1 => Class::Elf32,
            2 => Class::Elf64,
            _ => return Err(Error::BadMagic("ELF class")),
        };
        let endian = match ident[5] {
            1 => Endian::Little,
            2 => Endian::Big,
            _ => return Err(Error::BadMagic("ELF data encoding")),
        };
        let file_type = u16_e(data, 16, endian, "e_type")?;
        let machine = u16_e(data, 18, endian, "e_machine")?;
        // (shoff, shentsize, shnum, shstrndx) offsets from E2.
        let (shoff, shentsize, shnum, shstrndx) = match class {
            Class::Elf32 => (
                u64::from(u32_e(data, 32, endian, "e_shoff")?),
                u16_e(data, 46, endian, "e_shentsize")?,
                u16_e(data, 48, endian, "e_shnum")?,
                u16_e(data, 50, endian, "e_shstrndx")?,
            ),
            Class::Elf64 => (
                u64_e(data, 40, endian, "e_shoff")?,
                u16_e(data, 58, endian, "e_shentsize")?,
                u16_e(data, 60, endian, "e_shnum")?,
                u16_e(data, 62, endian, "e_shstrndx")?,
            ),
        };
        let mut elf = Self {
            data,
            class,
            endian,
            file_type,
            machine,
            sections: Vec::new(),
            shstrndx: 0,
            name_ends: OnceLock::new(),
        };
        if shoff == 0 {
            return Ok(elf);
        }
        let min_ent: u16 = match class {
            Class::Elf32 => 40,
            Class::Elf64 => 64,
        };
        if shentsize < min_ent {
            return Err(Error::Invalid("e_shentsize smaller than a section header"));
        }
        let h0 = elf.read_header(shoff)?;
        let count = if shnum == 0 {
            h0.size
        } else {
            u64::from(shnum)
        };
        if count > MAX_SECTIONS {
            return Err(Error::TooLarge("section count"));
        }
        let table_len = count * u64::from(shentsize);
        slice(data, shoff, table_len, "section header table")?;
        let mut sections = Vec::with_capacity(
            usize::try_from(count).map_err(|_| Error::TooLarge("section count"))?,
        );
        for i in 0..count {
            sections.push(elf.read_header(shoff + i * u64::from(shentsize))?);
        }
        let idx = if shstrndx == SHN_XINDEX {
            u64::from(h0.link)
        } else {
            u64::from(shstrndx)
        };
        if shstrndx != 0 && shstrndx < SHN_LORESERVE || shstrndx == SHN_XINDEX {
            elf.shstrndx = usize::try_from(idx).map_err(|_| Error::Invalid("e_shstrndx"))?;
            if elf.shstrndx >= sections.len() {
                return Err(Error::Invalid("e_shstrndx beyond the section count"));
            }
        }
        elf.sections = sections;
        Ok(elf)
    }

    fn read_header(&self, at: u64) -> Result<SectionHeader> {
        let (d, e) = (self.data, self.endian);
        Ok(match self.class {
            Class::Elf32 => SectionHeader {
                name: u32_e(d, at, e, "sh_name")?,
                kind: u32_e(d, at + 4, e, "sh_type")?,
                flags: u64::from(u32_e(d, at + 8, e, "sh_flags")?),
                offset: u64::from(u32_e(d, at + 16, e, "sh_offset")?),
                size: u64::from(u32_e(d, at + 20, e, "sh_size")?),
                link: u32_e(d, at + 24, e, "sh_link")?,
                info: u32_e(d, at + 28, e, "sh_info")?,
            },
            Class::Elf64 => SectionHeader {
                name: u32_e(d, at, e, "sh_name")?,
                kind: u32_e(d, at + 4, e, "sh_type")?,
                flags: u64_e(d, at + 8, e, "sh_flags")?,
                offset: u64_e(d, at + 24, e, "sh_offset")?,
                size: u64_e(d, at + 32, e, "sh_size")?,
                link: u32_e(d, at + 40, e, "sh_link")?,
                info: u32_e(d, at + 44, e, "sh_info")?,
            },
        })
    }

    /// Every section header, index 0 (the reserved null entry) included.
    #[must_use]
    pub fn sections(&self) -> &[SectionHeader] {
        &self.sections
    }

    /// The bytes of a section: empty for `SHT_NOBITS`, otherwise `sh_offset .. sh_offset + sh_size` checked
    /// against the file.
    ///
    /// # Errors
    ///
    /// [`Error::Truncated`] when the range is not inside the file.
    pub fn section_bytes(&self, h: &SectionHeader) -> Result<&'a [u8]> {
        if h.kind == SHT_NOBITS {
            return Ok(&[]);
        }
        slice(self.data, h.offset, h.size, "section contents")
    }

    /// The name of a section, bytes up to the first NUL in the name table.
    ///
    /// # Errors
    ///
    /// [`Error::Invalid`] when there is no name table or `sh_name` is outside it.
    pub fn section_name(&self, h: &SectionHeader) -> Result<&'a [u8]> {
        if h.name == 0 {
            return Ok(&[]);
        }
        let table = self
            .sections
            .get(self.shstrndx)
            .filter(|_| self.shstrndx != 0)
            .ok_or(Error::Invalid("no section name table"))?;
        let bytes = self.section_bytes(table)?;
        let from = usize::try_from(h.name).map_err(|_| Error::Invalid("sh_name"))?;
        let rest = bytes
            .get(from..)
            .ok_or(Error::Invalid("sh_name beyond the name table"))?;
        let ends = self.name_ends.get_or_init(|| {
            let mut starts: Vec<u32> = self.sections.iter().map(|s| s.name).collect();
            starts.sort_unstable();
            starts.dedup();
            name_ends(bytes, &starts)
        });
        // A header the caller built or changed may name an offset no header of the file has.
        Ok(
            match ends.binary_search_by_key(&h.name, |&(start, _)| start) {
                Ok(i) => &bytes[from..ends[i].1],
                Err(_) => cstr(rest),
            },
        )
    }

    /// All sections whose name equals `name`, in table order. A section whose name cannot be read never matches.
    pub fn sections_named<'s>(
        &'s self,
        name: &'s [u8],
    ) -> impl Iterator<Item = &'s SectionHeader> + 's {
        self.sections.iter().filter(move |h| self.name_is(h, name))
    }

    /// Whether [`Self::section_name`] is `name`, without reading further into the name table than `name` is long.
    pub(crate) fn name_is(&self, h: &SectionHeader, name: &[u8]) -> bool {
        if h.name == 0 {
            return name.is_empty();
        }
        if name.contains(&0) || self.shstrndx == 0 {
            return false;
        }
        let Some(table) = self.sections.get(self.shstrndx) else {
            return false;
        };
        let Ok(bytes) = self.section_bytes(table) else {
            return false;
        };
        usize::try_from(h.name)
            .ok()
            .and_then(|from| bytes.get(from..))
            .and_then(|rest| rest.strip_prefix(name))
            .is_some_and(|after| after.first().is_none_or(|&b| b == 0))
    }
}
