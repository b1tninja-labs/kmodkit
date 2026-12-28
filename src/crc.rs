//! Explaining a loader's "disagrees about version of symbol" (`docs/facts-modules.md` §4 and §10).

use std::collections::HashSet;

use crate::symvers::{Export, Symvers};
use crate::versions::VersionEntry;

/// How one import of a module compares with a kernel's export list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Verdict<'a> {
    /// Same CRC: the loader accepts the symbol.
    Match(&'a Export<'a>),
    /// Different CRC: `"<module>: disagrees about version of symbol <name>"`.
    Mismatch {
        /// The CRC word recorded in the module's `__versions` (or the extended table).
        module_crc: u64,
        /// The export it was compared with.
        export: &'a Export<'a>,
    },
    /// The kernel's list has no export of that name; the loader would report an unknown symbol, not a version error.
    NotExported,
}

/// One import and its verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Finding<'a> {
    /// The symbol name.
    pub name: &'a [u8],
    /// The comparison.
    pub verdict: Verdict<'a>,
    /// True when the export list names this symbol more than once (the first listing was used).
    pub ambiguous: bool,
}

/// The result of comparing a module's imports with an export list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Explanation<'a> {
    /// One finding per distinct imported name, in the order of first appearance in the module's table.
    pub findings: Vec<Finding<'a>>,
    /// Imports repeated under a name already seen; the loader stops at the first, so later ones never count.
    pub shadowed: usize,
}

impl<'a> Explanation<'a> {
    /// The findings that make the loader refuse the module.
    pub fn mismatches(&self) -> impl Iterator<Item = &Finding<'a>> {
        self.findings
            .iter()
            .filter(|f| matches!(f.verdict, Verdict::Mismatch { .. }))
    }
}

/// Compares `imports` (normally [`Module::imports`](crate::Module::imports)) with `kernel`.
///
/// An import absent from `kernel` is [`Verdict::NotExported`], which [`Explanation::mismatches`] leaves out although the
/// loader would normally report an unknown symbol; look at [`Explanation::findings`] for those. The version magic is a separate
/// check ([`same_magic`]).
///
/// ```
/// use kmodkit::crc::{self, Verdict};
/// use kmodkit::{Symvers, VersionEntry};
///
/// let kernel = Symvers::parse("0x11111111\tprintk\tvmlinux\tEXPORT_SYMBOL\t\n")?;
/// // From a module this is `Module::imports`.
/// let imports = [
///     VersionEntry { crc_word: 0x2222_2222, name: b"printk", unterminated: false },
///     VersionEntry { crc_word: 0x3333_3333, name: b"gone", unterminated: false },
/// ];
/// let explanation = crc::explain(&imports, &kernel);
/// assert!(matches!(explanation.findings[0].verdict, Verdict::Mismatch { .. }));
/// assert_eq!(explanation.findings[1].verdict, Verdict::NotExported);
/// assert_eq!(explanation.mismatches().count(), 1);
/// # Ok::<(), kmodkit::Error>(())
/// ```
///
/// Each distinct name is judged by its first table entry, as `check_version` does. An entry whose CRC word does not fit 32
/// bits never equals a CRC and is a mismatch.
#[must_use]
pub fn explain<'a>(imports: &[VersionEntry<'a>], kernel: &'a Symvers<'a>) -> Explanation<'a> {
    let mut findings: Vec<Finding<'a>> = Vec::new();
    let mut shadowed = 0;
    let mut seen = HashSet::new();
    for imp in imports {
        if !seen.insert(imp.name) {
            shadowed += 1;
            continue;
        }
        let name = core::str::from_utf8(imp.name).unwrap_or("");
        let mut found = kernel.lookup(name);
        let verdict = match found.next() {
            None => Verdict::NotExported,
            Some(e) if imp.crc_word == u64::from(e.crc) => Verdict::Match(e),
            Some(e) => Verdict::Mismatch {
                module_crc: imp.crc_word,
                export: e,
            },
        };
        let ambiguous = kernel.lookup(name).nth(1).is_some();
        findings.push(Finding {
            name: imp.name,
            verdict,
            ambiguous,
        });
    }
    Explanation { findings, shadowed }
}

/// The kernel's check of the version magic: when the module has CRCs the first space-delimited word of both strings (the
/// release) is skipped; otherwise the strings must be equal. This is `same_magic`.
#[must_use]
pub fn same_magic(module: &str, kernel: &str, has_crcs: bool) -> bool {
    if has_crcs {
        let skip = |s: &str| s.find(' ').unwrap_or(s.len());
        module[skip(module)..] == kernel[skip(kernel)..]
    } else {
        module == kernel
    }
}
