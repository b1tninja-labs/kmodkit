//! One `.ko` opened: the signature trailer split off, the ELF read, and the module sections located.

use crate::compress::Compression;
use crate::elf::{ET_REL, Elf};
use crate::error::{Error, Result};
use crate::exports::{self, Exports};
use crate::modinfo::ModInfo;
use crate::sig::{self, Signature};
use crate::versions::{self, ExtVersion, VersionEntry, Versions};

/// `SHF_ALLOC`.
const SHF_ALLOC: u64 = 2;

/// Things a loader would complain about that do not stop the read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Warning {
    /// No `.modinfo` section: the loader reports "missing .modinfo section or name field".
    MissingModinfo,
    /// No `.gnu.linkonce.this_module` section.
    MissingThisModule,
    /// `.modinfo` has strings without `=` or an unterminated last string.
    OddModinfo,
    /// Only one of `__version_ext_crcs` and `__version_ext_names` is present; the loader refuses such a module.
    HalfExtendedVersions,
}

/// An opened module. It borrows the bytes given to [`Module::parse`].
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct Module<'a> {
    /// The bytes the ELF was read from: the file without its signature trailer, which are the bytes a signature covers.
    pub image: &'a [u8],
    /// The ELF file, without the signature trailer.
    pub elf: Elf<'a>,
    /// The signature trailer, when the file ends with the marker.
    pub signature: Option<Signature<'a>>,
    /// `.modinfo`, when present.
    pub modinfo: Option<ModInfo<'a>>,
    /// `__versions`, when present with `SHF_ALLOC` set. To get the imports, use [`Module::imports`], which also
    /// covers the extended table.
    pub versions: Option<Versions<'a>>,
    /// The extended version pairs, when both sections are present.
    pub ext_versions: Option<Vec<ExtVersion<'a>>>,
    /// Non-fatal findings.
    pub warnings: Vec<Warning>,
}

impl<'a> Module<'a> {
    /// The symbols this module exports, read on request from `__ksymtab` and its companions.
    ///
    /// # Errors
    ///
    /// As [`exports::read`].
    pub fn exports(&self) -> Result<Exports<'a>> {
        exports::read(&self.elf)
    }

    /// The module's name as the loader sees it: the `name` array of `struct module`, in `.gnu.linkonce.this_module`
    /// (`docs/facts-modules.md` §3). The head of the struct is `state`, a two-word `list_head`, then the name of
    /// `64 - word` bytes, so it starts `3 * word` bytes in, `word` being 8 for ELF64 and 4 for ELF32. `None` when the
    /// module has no such section. The bytes up to the first NUL are returned; they are empty in an object `modpost`
    /// has not finished.
    ///
    /// # Errors
    ///
    /// [`Error::Truncated`] when the section ends inside the name field (it ends at `2 * word + 64`); [`Error::Invalid`] when the field has no
    /// NUL.
    pub fn this_module_name(&self) -> Result<Option<&'a [u8]>> {
        let Some(h) = self.elf.sections_named(b".gnu.linkonce.this_module").next() else {
            return Ok(None);
        };
        let bytes = self.elf.section_bytes(h)?;
        let word = self.elf.class.word();
        let field = bytes
            .get(3 * word..2 * word + 64)
            .ok_or(Error::Truncated("name of struct module"))?;
        let end = field
            .iter()
            .position(|&b| b == 0)
            .ok_or(Error::Invalid("name of struct module has no NUL"))?;
        Ok(Some(&field[..end]))
    }

    /// The import CRCs a current kernel compares: the extended pairs when present (read from v6.14 on), else
    /// `__versions`. An older kernel reads [`Module::versions`] only. `None` when the module has neither.
    ///
    /// Only symbols with a CRC entry are listed: `None` does not mean that the module imports nothing (a kernel built
    /// without MODVERSIONS records no table).
    #[must_use]
    pub fn imports(&self) -> Option<Vec<VersionEntry<'a>>> {
        match &self.ext_versions {
            Some(x) => Some(
                x.iter()
                    .map(|e| VersionEntry {
                        crc_word: u64::from(e.crc),
                        name: e.name,
                        unterminated: false,
                    })
                    .collect(),
            ),
            None => self.versions.as_ref().map(|v| v.entries.clone()),
        }
    }

    /// Opens an uncompressed `.ko`. A compressed file goes through [`crate::compress::plain_module`] first; passed
    /// here directly it is [`Error::Compressed`].
    ///
    /// ```no_run
    /// let ko = std::fs::read("foo.ko")?;
    /// let m = kmodkit::Module::parse(&ko)?;
    /// println!("{:?}", m.modinfo.as_ref().and_then(|i| i.license()));
    /// println!("{} imports with a CRC", m.imports().map_or(0, |i| i.len()));
    /// for e in &m.exports()?.entries {
    ///     println!("{}", String::from_utf8_lossy(e.name));
    /// }
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// Any error of the ELF, signature, `.modinfo` and version readers; [`Error::Invalid`] when the file is not
    /// `ET_REL` or has more than one `.modinfo` (the loader's rule: "Only one .modinfo section must exist").
    pub fn parse(file: &'a [u8]) -> Result<Self> {
        if let Some(format) = Compression::sniff(file) {
            return Err(Error::Compressed(format));
        }
        let signature = sig::find(file)?;
        let image = signature.as_ref().map_or(file, |s| &file[..s.signed_len]);
        let elf = Elf::parse(image)?;
        if elf.file_type != ET_REL {
            return Err(Error::Invalid("not a relocatable object (ET_REL)"));
        }
        let mut warnings = Vec::new();
        let one = |name: &'static [u8], what: &'static str| -> Result<Option<&'a [u8]>> {
            let mut it = elf.sections_named(name);
            let first = it.next();
            if it.next().is_some() {
                return Err(Error::Invalid(what));
            }
            first.map(|h| elf.section_bytes(h)).transpose()
        };
        let modinfo = one(b".modinfo", "more than one .modinfo section")?
            .map(ModInfo::parse)
            .transpose()?;
        match &modinfo {
            None => warnings.push(Warning::MissingModinfo),
            Some(m) if m.without_equals > 0 || m.unterminated_tail => {
                warnings.push(Warning::OddModinfo);
            }
            Some(_) => {}
        }
        if one(
            b".gnu.linkonce.this_module",
            "more than one .gnu.linkonce.this_module section",
        )?
        .is_none()
        {
            warnings.push(Warning::MissingThisModule);
        }
        // The loader takes the first of these that has `SHF_ALLOC` and ignores the others (`find_sec`).
        let loaded = |name: &'static [u8]| -> Result<Option<&'a [u8]>> {
            elf.sections_named(name)
                .find(|h| h.flags & SHF_ALLOC != 0)
                .map(|h| elf.section_bytes(h))
                .transpose()
        };
        let versions = loaded(b"__versions")?
            .map(|s| Versions::parse(s, elf.class, elf.endian))
            .transpose()?;
        let crcs = loaded(b"__version_ext_crcs")?;
        let names = loaded(b"__version_ext_names")?;
        let ext_versions = match (crcs, names) {
            (Some(c), Some(n)) => Some(versions::parse_extended(c, n, elf.endian)?),
            (None, None) => None,
            _ => {
                warnings.push(Warning::HalfExtendedVersions);
                None
            }
        };
        Ok(Self {
            image,
            elf,
            signature,
            modinfo,
            versions,
            ext_versions,
            warnings,
        })
    }
}
