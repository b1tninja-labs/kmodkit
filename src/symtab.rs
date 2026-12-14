//! `.symtab` and `SHT_RELA` of an `ELFCLASS64` relocatable object, the part the export tables need.
//!
//! Layouts are the gABI's `Elf64_Sym` and `Elf64_Rela` (§4.symtab, §4.reloc) and its section types and special
//! indexes (§4.sheader); see `docs/sources.md`. Nothing here interprets a relocation type: that is the processor
//! supplement's, and `exports` applies it.

use std::collections::BTreeMap;

use crate::bytes::{cstr, slice, u16_e, u32_e, u64_e};
use crate::elf::Elf;
use crate::error::{Error, Result};

const SHT_SYMTAB: u32 = 2;
const SHT_RELA: u32 = 4;
const SHT_REL: u32 = 9;
const SHT_SYMTAB_SHNDX: u32 = 18;

const SHN_UNDEF: u16 = 0;
const SHN_LORESERVE: u16 = 0xff00;
const SHN_ABS: u16 = 0xfff1;
const SHN_XINDEX: u16 = 0xffff;

const STB_WEAK: u8 = 2;

const SYM_SIZE: u64 = 24;
const RELA_SIZE: u64 = 24;

/// Where a symbol is defined.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    Undefined,
    Absolute,
    Section(usize),
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Symbol {
    name: u32,
    pub weak: bool,
    pub place: Place,
    pub value: u64,
}

/// One symbol table with its string table and, when present, its extended section indexes.
pub(crate) struct SymTab<'a> {
    elf_sections: usize,
    syms: &'a [u8],
    names: &'a [u8],
    shndx: Option<&'a [u8]>,
}

impl<'a> SymTab<'a> {
    /// The symbol table at section index `at`, as a relocation section's `sh_link` names it.
    pub fn open(elf: &Elf<'a>, at: usize) -> Result<Self> {
        let sections = elf.sections();
        let head = sections
            .get(at)
            .filter(|h| h.kind == SHT_SYMTAB)
            .ok_or(Error::Invalid(
                "relocation section does not link to a symbol table",
            ))?;
        let strings = usize::try_from(head.link)
            .ok()
            .and_then(|i| sections.get(i))
            .ok_or(Error::Invalid("symbol table without a string table"))?;
        let mut extended = sections.iter().filter(|h| {
            h.kind == SHT_SYMTAB_SHNDX && usize::try_from(h.link).is_ok_and(|l| l == at)
        });
        let shndx = extended.next().map(|h| elf.section_bytes(h)).transpose()?;
        Ok(Self {
            elf_sections: sections.len(),
            syms: elf.section_bytes(head)?,
            names: elf.section_bytes(strings)?,
            shndx,
        })
    }

    pub fn get(&self, elf: &Elf<'_>, index: u32) -> Result<Symbol> {
        let e = elf.endian;
        let at = u64::from(index) * SYM_SIZE;
        let s = slice(self.syms, at, SYM_SIZE, "symbol table entry")?;
        let name = u32_e(s, 0, e, "st_name")?;
        let info = s[4];
        let place = match u16_e(s, 6, e, "st_shndx")? {
            SHN_UNDEF => Place::Undefined,
            SHN_ABS => Place::Absolute,
            SHN_XINDEX => {
                let table = self
                    .shndx
                    .ok_or(Error::Invalid("SHN_XINDEX without SHT_SYMTAB_SHNDX"))?;
                let real = u32_e(table, u64::from(index) * 4, e, "extended section index")?;
                self.section(real)?
            }
            n if n >= SHN_LORESERVE => {
                return Err(Error::Unsupported("symbol in a reserved section index"));
            }
            n => self.section(u32::from(n))?,
        };
        Ok(Symbol {
            name,
            weak: info >> 4 == STB_WEAK,
            place,
            value: u64_e(s, 8, e, "st_value")?,
        })
    }

    fn section(&self, index: u32) -> Result<Place> {
        usize::try_from(index)
            .ok()
            .filter(|&i| i != 0 && i < self.elf_sections)
            .map(Place::Section)
            .ok_or(Error::Invalid("symbol section index"))
    }

    /// The symbol's name, at most `max` bytes.
    pub fn name(&self, symbol: &Symbol, max: usize) -> Result<&'a [u8]> {
        let rest = usize::try_from(symbol.name)
            .ok()
            .and_then(|i| self.names.get(i..))
            .ok_or(Error::Invalid("st_name beyond the string table"))?;
        let name = cstr(&rest[..rest.len().min(max + 1)]);
        if name.len() > max {
            return Err(Error::TooLarge("symbol name"));
        }
        Ok(name)
    }
}

/// One `Elf64_Rela`, its place already the map key.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Rela {
    pub kind: u32,
    pub symbol: u32,
    pub addend: i64,
}

/// The relocations of one section, by `r_offset`.
pub(crate) struct Relocations {
    /// Section index of the symbol table they use.
    pub symtab: usize,
    pub at: BTreeMap<u64, Rela>,
}

/// The `SHT_RELA` entries that apply to section `target`, without the types in `none`; `None` when there is no
/// relocation section for it. Two entries for one place (a composed relocation) and two relocation sections for one
/// target are refused, as is the `SHT_REL` form.
pub(crate) fn relocations(
    elf: &Elf<'_>,
    target: usize,
    none: &[u32],
    cap: usize,
) -> Result<Option<Relocations>> {
    let mut found = None;
    for h in elf.sections() {
        if !matches!(h.kind, SHT_RELA | SHT_REL) || usize::try_from(h.info) != Ok(target) {
            continue;
        }
        if h.kind == SHT_REL {
            return Err(Error::Unsupported("SHT_REL relocations"));
        }
        if found.replace(h).is_some() {
            return Err(Error::Invalid("two relocation sections for one section"));
        }
    }
    let Some(h) = found else {
        return Ok(None);
    };
    let bytes = elf.section_bytes(h)?;
    let len = bytes.len() as u64;
    if len % RELA_SIZE != 0 {
        return Err(Error::Invalid("relocation section size"));
    }
    if usize::try_from(len / RELA_SIZE).map_or(true, |n| n > cap) {
        return Err(Error::TooLarge("relocation count"));
    }
    let e = elf.endian;
    let mut at = BTreeMap::new();
    for i in 0..len / RELA_SIZE {
        let p = i * RELA_SIZE;
        let offset = u64_e(bytes, p, e, "r_offset")?;
        let info = u64_e(bytes, p + 8, e, "r_info")?;
        let addend = u64_e(bytes, p + 16, e, "r_addend")?;
        // ELF64_R_SYM and ELF64_R_TYPE: the halves of r_info.
        let kind = u32::try_from(info & u64::from(u32::MAX)).unwrap_or_default();
        if none.contains(&kind) {
            continue;
        }
        let rela = Rela {
            kind,
            symbol: u32::try_from(info >> 32).unwrap_or_default(),
            addend: i64::from_ne_bytes(addend.to_ne_bytes()),
        };
        if at.insert(offset, rela).is_some() {
            return Err(Error::Invalid("two relocations for one place"));
        }
    }
    let symtab = usize::try_from(h.link).map_err(|_| Error::Invalid("sh_link"))?;
    Ok(Some(Relocations { symtab, at }))
}
