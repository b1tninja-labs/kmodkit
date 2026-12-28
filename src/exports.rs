//! The exported symbols of a `.ko`: `__ksymtab`, `__kcrctab` and `__kflagstab` of the relocatable file.
//!
//! In an `ET_REL` file the pointer fields of a `kernel_symbol` are carried by relocations, so each field is read from
//! the `SHT_RELA` entry at its place: the target is the symbol plus the addend, the `S + A` of the relocation's
//! operation. For the place-relative (`PREL32`) form the operation is `S + A - P` and the kernel adds `P` back, so
//! the target is the same. Layouts of `struct kernel_symbol` and of the CRC words are `vmlinuxkit`'s
//! (`docs/facts-kallsyms.md` §2), relocation numbers are the psABIs'; `docs/facts-modules.md` §5 states what differs
//! in a `.ko` and `docs/sources.md` cites each number.
//!
//! x86-64 and `AArch64` only. Another machine with export tables is [`Error::Unsupported`], never a guess.

use crate::bytes::{Endian, u32_e};
use crate::elf::{Class, ET_REL, Elf};
use crate::error::{Error, Result};
use crate::symtab::{Place, Rela, SymTab, relocations};

/// The most exports read from one module; the crate's cap.
pub const MAX_EXPORTS: usize = 1 << 20;
/// The most bytes read while scanning for string ends, over one module: a hostile table can point millions of
/// relocations at one long string. It also bounds what a caller printing every name and namespace can be made to write.
pub const MAX_STRING_WORK: usize = 1 << 23;
/// The longest symbol or namespace name accepted, in bytes; the crate's cap.
pub const MAX_NAME: usize = 4096;

const EM_X86_64: u16 = 62;
const EM_AARCH64: u16 = 183;

/// `KSYM_FLAG_GPL_ONLY`.
const FLAG_GPL_ONLY: u8 = 1;

/// The relocation types of one machine that an export table may carry.
struct Machine {
    /// Types that do nothing.
    none: &'static [u32],
    /// 64-bit `S + A`.
    abs64: u32,
    /// 32-bit `S + A`.
    abs32: u32,
    /// 32-bit `S + A - P`.
    pc32: u32,
}

/// `R_X86_64_NONE`, `_64`, `_32`, `_PC32`.
const X86_64: Machine = Machine {
    none: &[0],
    abs64: 1,
    abs32: 10,
    pc32: 2,
};

/// `R_AARCH64_NONE` (0 and the withdrawn 256), `_ABS64`, `_ABS32`, `_PREL32`.
const AARCH64: Machine = Machine {
    none: &[0, 256],
    abs64: 257,
    abs32: 258,
    pc32: 261,
};

fn machine(elf: &Elf<'_>) -> Result<&'static Machine> {
    match (elf.machine, elf.class, elf.endian) {
        (EM_X86_64, Class::Elf64, Endian::Little) => Ok(&X86_64),
        (EM_AARCH64, Class::Elf64, _) => Ok(&AARCH64),
        _ => Err(Error::Unsupported(
            "exports of a module for this machine, class or byte order",
        )),
    }
}

/// The shape of one `__ksymtab` entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Layout {
    /// `value`, `name` as 8-byte addresses (before v5.4).
    Absolute,
    /// `value`, `name`, `namespace` as 8-byte addresses.
    AbsoluteNs,
    /// `value_offset`, `name_offset` as 4-byte place-relative words (before v5.4).
    Prel32,
    /// `value_offset`, `name_offset`, `namespace_offset`.
    Prel32Ns,
}

impl Layout {
    const fn of(relative: bool, fields: u64) -> Self {
        match (relative, fields) {
            (true, 3) => Self::Prel32Ns,
            (true, _) => Self::Prel32,
            (false, 3) => Self::AbsoluteNs,
            (false, _) => Self::Absolute,
        }
    }
}

/// What an export's `value` field points at, as far as the object file says. A `.ko` has no addresses yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Value<'a> {
    /// `offset` bytes into the section with this index in [`Elf::sections`].
    Section {
        /// Section header index.
        index: usize,
        /// Offset from the start of that section.
        offset: u64,
    },
    /// An absolute value.
    Absolute(u64),
    /// A symbol the module does not define, by name.
    Undefined(&'a [u8]),
}

/// One exported symbol of a `.ko`. A line of `Module.symvers` is [`crate::symvers::Export`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Export<'a> {
    /// The exported name, from `__ksymtab_strings`.
    pub name: &'a [u8],
    /// The symbol namespace; `None` when there is none.
    pub namespace: Option<&'a [u8]>,
    /// The modversions CRC; `None` when the module carries none for this symbol.
    pub crc: Option<u32>,
    /// `EXPORT_SYMBOL_GPL`.
    pub gpl_only: bool,
    /// Where the exported object is.
    pub value: Value<'a>,
}

/// Every export of a module.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Exports<'a> {
    /// The entry shape of the tables; `None` when nothing is exported.
    pub layout: Option<Layout>,
    /// In table order: `__ksymtab`, then `__ksymtab_gpl`.
    pub entries: Vec<Export<'a>>,
    /// The module has `__kflagstab` and also a `_gpl` table, which a v7.1 loader ignores with a warning; this reader
    /// ignores it too.
    pub ignored_gpl_tables: bool,
}

impl<'a> Exports<'a> {
    /// The first export with this name.
    #[must_use]
    pub fn get(&self, name: &[u8]) -> Option<&Export<'a>> {
        self.entries.iter().find(|e| e.name == name)
    }
}

/// A named section: its index and bytes. More than one of a name is refused.
fn section<'a>(elf: &Elf<'a>, name: &[u8]) -> Result<Option<(usize, &'a [u8])>> {
    let mut found = None;
    for (i, h) in elf.sections().iter().enumerate() {
        if elf.name_is(h, name) && found.replace((i, h)).is_some() {
            return Err(Error::Invalid("more than one export table of a name"));
        }
    }
    found
        .map(|(i, h)| Ok((i, elf.section_bytes(h)?)))
        .transpose()
}

/// A section that exists and has bytes.
fn filled<'a>(elf: &Elf<'a>, name: &[u8]) -> Result<Option<(usize, &'a [u8])>> {
    Ok(section(elf, name)?.filter(|(_, b)| !b.is_empty()))
}

/// What one relocated field points at.
struct Field<'a> {
    value: Value<'a>,
    /// The string there, when the target is in `__ksymtab_strings`.
    string: Option<&'a [u8]>,
}

struct Reader<'e, 'a> {
    elf: &'e Elf<'a>,
    machine: &'static Machine,
    /// Which sections are `__ksymtab_strings`.
    strings: Vec<bool>,
    /// Bytes scanned so far by [`Reader::string`].
    work: std::cell::Cell<usize>,
}

impl<'a> Reader<'_, 'a> {
    fn field(&self, symbols: &SymTab<'a>, r: Rela) -> Result<Field<'a>> {
        let absolute = |value| {
            Ok(Field {
                value: Value::Absolute(value),
                string: None,
            })
        };
        // STN_UNDEF: "the relocation uses 0 as the symbol value".
        if r.symbol == 0 {
            return absolute(u64::from_ne_bytes(r.addend.to_ne_bytes()));
        }
        let symbol = symbols.get(self.elf, r.symbol)?;
        match symbol.place {
            Place::Undefined => {
                let name = symbols.name(&symbol, MAX_NAME)?;
                self.charge(name.len() + 1)?;
                Ok(Field {
                    value: Value::Undefined(name),
                    string: None,
                })
            }
            Place::Absolute => absolute(symbol.value.wrapping_add_signed(r.addend)),
            Place::Section(index) => {
                let head = &self.elf.sections()[index];
                let offset = symbol
                    .value
                    .checked_add_signed(r.addend)
                    .filter(|&o| o <= head.size)
                    .ok_or(Error::Invalid("relocation target outside its section"))?;
                let string = if self.strings[index] {
                    Some(self.string(index, offset)?)
                } else {
                    None
                };
                Ok(Field {
                    value: Value::Section { index, offset },
                    string,
                })
            }
        }
    }

    /// Counts `bytes` of string scanning against [`MAX_STRING_WORK`].
    fn charge(&self, bytes: usize) -> Result<()> {
        let work = self.work.get().saturating_add(bytes);
        if work > MAX_STRING_WORK {
            return Err(Error::TooLarge("export string work"));
        }
        self.work.set(work);
        Ok(())
    }

    /// A NUL-terminated string of at most [`MAX_NAME`] bytes.
    fn string(&self, index: usize, offset: u64) -> Result<&'a [u8]> {
        let bytes = self.elf.section_bytes(&self.elf.sections()[index])?;
        let rest = usize::try_from(offset)
            .ok()
            .and_then(|o| bytes.get(o..))
            .ok_or(Error::Invalid("string outside __ksymtab_strings"))?;
        let window = &rest[..rest.len().min(MAX_NAME + 1)];
        let end = window.iter().position(|&b| b == 0);
        self.charge(end.map_or(window.len(), |e| e + 1))?;
        match end {
            Some(end) => Ok(&window[..end]),
            None if window.len() > MAX_NAME => Err(Error::TooLarge("export name")),
            None => Err(Error::Invalid("unterminated export name")),
        }
    }

    /// One `__ksymtab`-shaped table, without CRCs and flags.
    fn table(
        &self,
        index: usize,
        bytes: &[u8],
        gpl_only: bool,
    ) -> Result<(Layout, Vec<Export<'a>>)> {
        let relocs = relocations(self.elf, index, self.machine.none, 3 * MAX_EXPORTS)?
            .ok_or(Error::Invalid("export table without relocations"))?;
        let kind = relocs
            .at
            .values()
            .next()
            .ok_or(Error::Invalid("export table without relocations"))?
            .kind;
        let relative = if kind == self.machine.pc32 {
            true
        } else if kind == self.machine.abs64 {
            false
        } else {
            return Err(Error::Unsupported("relocation type in an export table"));
        };
        let word: u64 = if relative { 4 } else { 8 };
        let len = bytes.len() as u64;
        let symbols = SymTab::open(self.elf, relocs.symtab)?;
        let mut fields = std::collections::BTreeMap::new();
        for (&at, &r) in &relocs.at {
            if r.kind != kind {
                return Err(Error::Unsupported(
                    "mixed relocation types in an export table",
                ));
            }
            if at % word != 0 || at >= len {
                return Err(Error::Invalid("relocation off a field of the export table"));
            }
            fields.insert(at, self.field(&symbols, r)?);
        }
        // The two shapes differ in where names and values fall, so only one can hold.
        let fits = |n: u64| {
            let stride = n * word;
            len % stride == 0
                && (0..len / stride).all(|i| {
                    let base = i * stride;
                    let value = fields.get(&base).is_some_and(|f| f.string.is_none());
                    let name = fields
                        .get(&(base + word))
                        .is_some_and(|f| f.string.is_some());
                    // An unrelocated namespace is the literal 0 of a symbol without one.
                    let namespace = n == 2
                        || match fields.get(&(base + 2 * word)) {
                            Some(f) => f.string.is_some(),
                            None => usize::try_from(base + 2 * word)
                                .ok()
                                .zip(usize::try_from(base + stride).ok())
                                .and_then(|(a, b)| bytes.get(a..b))
                                .is_some_and(|b| b.iter().all(|&x| x == 0)),
                        };
                    value && name && namespace
                })
        };
        let n = match (fits(3), fits(2)) {
            (true, false) => 3,
            (false, true) => 2,
            (true, true) => return Err(Error::Invalid("export table layout is ambiguous")),
            (false, false) => {
                return Err(Error::Invalid("export table fits no kernel_symbol layout"));
            }
        };
        let stride = n * word;
        let count = usize::try_from(len / stride)
            .ok()
            .filter(|&c| c <= MAX_EXPORTS)
            .ok_or(Error::TooLarge("export count"))?;
        let mut out = Vec::with_capacity(count);
        for base in (0..len).step_by(usize::try_from(stride).map_err(|_| Error::Invalid("stride"))?)
        {
            let missing = Error::Invalid("export table fits no kernel_symbol layout");
            let value = fields.get(&base).ok_or(missing)?.value;
            let name = fields
                .get(&(base + word))
                .and_then(|f| f.string)
                .ok_or(missing)?;
            if name.is_empty() {
                return Err(Error::Invalid("empty export name"));
            }
            let namespace = if n == 3 {
                fields
                    .get(&(base + 2 * word))
                    .and_then(|f| f.string)
                    .filter(|s| !s.is_empty())
            } else {
                None
            };
            out.push(Export {
                name,
                namespace,
                crc: None,
                gpl_only,
                value,
            });
        }
        Ok((Layout::of(relative, n), out))
    }

    /// Fills the CRCs of one table from its `__kcrctab`: a literal word from v5.19, before that a 32-bit `S + A`
    /// against the absolute symbol `__crc_<name>`.
    fn crcs(&self, index: usize, bytes: &[u8], entries: &mut [Export<'a>]) -> Result<()> {
        if bytes.len() as u64 != 4 * entries.len() as u64 {
            return Err(Error::Invalid("__kcrctab does not pair with __ksymtab"));
        }
        let relocs = relocations(self.elf, index, self.machine.none, MAX_EXPORTS)?;
        let symbols = match &relocs {
            Some(r) if !r.at.is_empty() => Some(SymTab::open(self.elf, r.symtab)?),
            _ => None,
        };
        if let Some(r) = &relocs {
            if r.at
                .keys()
                .any(|&at| at % 4 != 0 || at >= bytes.len() as u64)
            {
                return Err(Error::Invalid("relocation off a word of __kcrctab"));
            }
        }
        for (i, entry) in entries.iter_mut().enumerate() {
            let at = 4 * i as u64;
            let Some(r) = relocs.as_ref().and_then(|r| r.at.get(&at)) else {
                entry.crc = Some(u32_e(bytes, at, self.elf.endian, "CRC word")?);
                continue;
            };
            if r.kind != self.machine.abs32 {
                return Err(Error::Unsupported("relocation type in __kcrctab"));
            }
            let symbols = symbols.as_ref().ok_or(Error::Invalid("no symbol table"))?;
            let symbol = symbols.get(self.elf, r.symbol)?;
            entry.crc = match symbol.place {
                Place::Absolute => Some(
                    symbol
                        .value
                        .checked_add_signed(r.addend)
                        .and_then(|v| u32::try_from(v).ok())
                        .ok_or(Error::Invalid("CRC wider than 32 bits"))?,
                ),
                // genksyms made no CRC and the weak reference stays.
                Place::Undefined if symbol.weak => None,
                Place::Undefined => return Err(Error::Invalid("CRC symbol is undefined")),
                Place::Section(_) => {
                    return Err(Error::Unsupported("CRC relocation against a section"));
                }
            };
        }
        Ok(())
    }
}

/// Reads the export tables of a relocatable module. A module that exports nothing gives no entries, whatever its
/// machine.
///
/// # Errors
///
/// [`Error::Unsupported`] for a machine other than x86-64 and `AArch64`, a relocation type or form this reader does
/// not apply, and the pre-v5.12 `_unused` and `_gpl_future` tables; [`Error::Invalid`], [`Error::Truncated`] or
/// [`Error::TooLarge`] for tables, relocations, symbols or names that do not agree with each other or the file.
pub fn read<'a>(elf: &Elf<'a>) -> Result<Exports<'a>> {
    if elf.file_type != ET_REL {
        return Err(Error::Invalid("not a relocatable object (ET_REL)"));
    }
    for name in [
        &b"__ksymtab_unused"[..],
        b"__ksymtab_unused_gpl",
        b"__ksymtab_gpl_future",
    ] {
        if filled(elf, name)?.is_some() {
            return Err(Error::Unsupported("unused or gpl_future export tables"));
        }
    }
    let flags = section(elf, b"__kflagstab")?;
    let ignored_gpl_tables = flags.is_some()
        && (section(elf, b"__ksymtab_gpl")?.is_some() || section(elf, b"__kcrctab_gpl")?.is_some());
    let tables: [(&[u8], &[u8], bool); 2] = [
        (b"__ksymtab", b"__kcrctab", false),
        (b"__ksymtab_gpl", b"__kcrctab_gpl", true),
    ];
    let tables = &tables[..if flags.is_some() { 1 } else { 2 }];
    let mut out = Exports {
        layout: None,
        entries: Vec::new(),
        ignored_gpl_tables,
    };
    let mut reader = None;
    for &(table, crc_table, gpl_only) in tables {
        let crcs = filled(elf, crc_table)?;
        let Some((index, bytes)) = filled(elf, table)? else {
            if crcs.is_some() {
                return Err(Error::Invalid("__kcrctab does not pair with __ksymtab"));
            }
            continue;
        };
        let reader = match &mut reader {
            Some(r) => r,
            empty => empty.insert(Reader {
                elf,
                machine: machine(elf)?,
                strings: elf
                    .sections()
                    .iter()
                    .map(|h| elf.name_is(h, b"__ksymtab_strings"))
                    .collect(),
                work: std::cell::Cell::new(0),
            }),
        };
        let (layout, mut entries) = reader.table(index, bytes, gpl_only)?;
        if out.layout.replace(layout).is_some_and(|l| l != layout) {
            return Err(Error::Invalid("export tables of different layouts"));
        }
        if let Some((index, bytes)) = crcs {
            reader.crcs(index, bytes, &mut entries)?;
        }
        out.entries.append(&mut entries);
        if out.entries.len() > MAX_EXPORTS {
            return Err(Error::TooLarge("export count"));
        }
    }
    if let Some((_, bytes)) = flags {
        if bytes.len() != out.entries.len() {
            return Err(Error::Invalid("__kflagstab does not pair with __ksymtab"));
        }
        for (entry, &f) in out.entries.iter_mut().zip(bytes) {
            entry.gpl_only = f & FLAG_GPL_ONLY != 0;
        }
    }
    Ok(out)
}
