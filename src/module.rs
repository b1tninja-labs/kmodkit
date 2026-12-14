//! One `.ko` opened: the signature trailer split off, the ELF read, and the module sections located.

use crate::elf::{ET_REL, Elf};
use crate::error::{Error, Result};
use crate::exports::{self, Exports};
use crate::modinfo::ModInfo;
use crate::sig::{self, Signature};
use crate::versions::{self, ExtVersion, Versions};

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

/// An opened module.
#[derive(Debug, Clone)]
pub struct Module<'a> {
    /// The bytes the ELF was read from: the file without its signature trailer, which are the bytes a signature covers.
    pub image: &'a [u8],
    /// The ELF file, without the signature trailer.
    pub elf: Elf<'a>,
    /// The signature trailer, when the file ends with the marker.
    pub signature: Option<Signature<'a>>,
    /// `.modinfo`, when present.
    pub modinfo: Option<ModInfo<'a>>,
    /// `__versions`, when present.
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

    /// Opens an uncompressed `.ko`. A compressed file goes through [`crate::compress::plain_module`] first.
    ///
    /// # Errors
    ///
    /// Any error of the ELF, signature, `.modinfo` and version readers; [`Error::Invalid`] when the file is not
    /// `ET_REL` or has more than one `.modinfo` (the loader's rule: "Only one .modinfo section must exist").
    pub fn parse(file: &'a [u8]) -> Result<Self> {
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
        let versions = one(b"__versions", "more than one __versions section")?
            .map(|s| Versions::parse(s, elf.class, elf.endian))
            .transpose()?;
        let crcs = one(
            b"__version_ext_crcs",
            "more than one __version_ext_crcs section",
        )?;
        let names = one(
            b"__version_ext_names",
            "more than one __version_ext_names section",
        )?;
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
