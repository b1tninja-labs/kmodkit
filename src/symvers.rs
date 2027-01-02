//! `Module.symvers`: the export list of a kernel build (`docs/facts-modules.md` §7).

use std::collections::HashMap;

use crate::error::{Error, Result};

/// One exported symbol, as a `Module.symvers` line lists it. `kmodkit::Export` at the crate root is the other type,
/// [`crate::exports::Export`], read from a `.ko`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Export<'a> {
    /// The CRC.
    pub crc: u32,
    /// The symbol name.
    pub name: &'a str,
    /// The exporting module (`vmlinux` for the kernel proper).
    pub module: &'a str,
    /// True for `EXPORT_SYMBOL_GPL` (and the old `EXPORT_UNUSED_SYMBOL_GPL`).
    pub gpl_only: bool,
    /// The namespace, empty for none.
    pub namespace: &'a str,
}

/// A parsed `Module.symvers`.
#[derive(Debug, Clone, Default)]
pub struct Symvers<'a> {
    exports: Vec<Export<'a>>,
    index: HashMap<&'a str, Vec<usize>>,
    /// 1-based numbers of lines whose export kind is not one `modpost` has written (see [`Symvers::parse`]); they are not
    /// in [`Symvers::exports`].
    pub unknown_kind_lines: Vec<usize>,
}

impl<'a> Symvers<'a> {
    /// Parses the tab-separated fields of every line, in any of the three orders `write_dump` has used:
    /// `crc symbol module kind namespace` (current), `crc symbol namespace module kind` (v5.4) and
    /// `crc symbol module kind` (v4.19).
    ///
    /// # Errors
    ///
    /// [`Error::BadLine`] for a line with too few fields, an empty symbol or module, or a CRC that is not hex
    /// (an optional `0x` is allowed) or does not fit 32 bits. This is stricter than `modpost`'s `read_dump`, which reads the
    /// CRC with `strtoul` into an `unsigned int` (silently truncating, and taking an empty field as 0); `modpost` never
    /// writes such a line.
    pub fn parse(text: &'a str) -> Result<Self> {
        let mut out = Self::default();
        let body = text.strip_suffix('\n').unwrap_or(text);
        if body.is_empty() {
            return Ok(out);
        }
        for (i, line) in body.split('\n').enumerate() {
            let n = i + 1;
            let f: Vec<&'a str> = line.splitn(5, '\t').collect();
            let is_kind = |s: &str| s.starts_with("EXPORT_");
            let (crc, name, module, kind, namespace) = match *f.as_slice() {
                [crc, name, module, kind] if is_kind(kind) => (crc, name, module, kind, ""),
                // v5.4 put the namespace third, so its kind is last.
                [crc, name, namespace, module, kind] if !is_kind(module) && is_kind(kind) => {
                    (crc, name, module, kind, namespace)
                }
                [crc, name, module, kind, namespace] => (crc, name, module, kind, namespace),
                _ => return Err(Error::BadLine(n, "too few tab-separated fields")),
            };
            if name.is_empty() || module.is_empty() {
                return Err(Error::BadLine(n, "empty symbol or module"));
            }
            let digits = crc
                .strip_prefix("0x")
                .or_else(|| crc.strip_prefix("0X"))
                .unwrap_or(crc);
            let crc = u32::from_str_radix(digits, 16)
                .map_err(|_| Error::BadLine(n, "crc is not a 32-bit hex number"))?;
            let gpl_only = match kind {
                "EXPORT_SYMBOL_GPL" | "EXPORT_UNUSED_SYMBOL_GPL" => true,
                "EXPORT_SYMBOL" | "EXPORT_UNUSED_SYMBOL" | "EXPORT_SYMBOL_GPL_FUTURE" => false,
                _ => {
                    out.unknown_kind_lines.push(n);
                    continue;
                }
            };
            out.index.entry(name).or_default().push(out.exports.len());
            out.exports.push(Export {
                crc,
                name,
                module,
                gpl_only,
                namespace,
            });
        }
        Ok(out)
    }

    /// Every export, in file order.
    #[must_use]
    pub fn exports(&self) -> &[Export<'a>] {
        &self.exports
    }

    /// Every export of `name` (normally one; a name listed twice is kept twice).
    pub fn lookup<'s>(&'s self, name: &str) -> impl Iterator<Item = &'s Export<'a>> + 's {
        self.index
            .get(name)
            .into_iter()
            .flatten()
            .map(|&i| &self.exports[i])
    }
}
