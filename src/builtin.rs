//! What a kernel build records about its built-in modules (`docs/facts-modules.md` §11): the strings of
//! `modules.builtin.modinfo` and the path list `modules.builtin`.

use std::collections::BTreeSet;

use crate::error::{Error, Result};
use crate::modinfo::{Entry, MAX_ENTRIES, ModInfo, next_string};

/// One `module.tag=value` string.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct BuiltinEntry<'a> {
    /// Everything before the first `.`.
    pub module: &'a [u8],
    /// The `tag=value` after it.
    pub entry: Entry<'a>,
}

/// The parsed `modules.builtin.modinfo`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltinModinfo<'a> {
    entries: Vec<BuiltinEntry<'a>>,
    /// Strings without a non-empty module name followed by `.` ahead of any `=`.
    pub without_module: usize,
    /// Strings with a module prefix but no `=` after it.
    pub without_equals: usize,
    /// True when the last string has no NUL.
    pub unterminated_tail: bool,
}

impl<'a> BuiltinModinfo<'a> {
    /// Splits the file into strings at NULs (runs of them are skipped) and each string into module, tag and value.
    ///
    /// # Errors
    ///
    /// [`Error::TooLarge`] above [`MAX_ENTRIES`] strings.
    pub fn parse(file: &'a [u8]) -> Result<Self> {
        let mut out = Self {
            entries: Vec::new(),
            without_module: 0,
            without_equals: 0,
            unterminated_tail: false,
        };
        let mut rest = file;
        let mut count = 0usize;
        while let Some((s, terminated)) = next_string(&mut rest) {
            count += 1;
            if count > MAX_ENTRIES {
                return Err(Error::TooLarge("builtin modinfo strings"));
            }
            out.unterminated_tail = !terminated;
            let dot = s.iter().position(|&b| b == b'.' || b == b'=');
            let Some(dot) = dot.filter(|&d| d > 0 && s[d] == b'.') else {
                out.without_module += 1;
                continue;
            };
            let tagged = &s[dot + 1..];
            let Some(eq) = tagged.iter().position(|&b| b == b'=') else {
                out.without_equals += 1;
                continue;
            };
            out.entries.push(BuiltinEntry {
                module: &s[..dot],
                entry: Entry {
                    key: &tagged[..eq],
                    value: &tagged[eq + 1..],
                },
            });
        }
        Ok(out)
    }

    /// Every well-formed string, in file order.
    #[must_use]
    pub fn entries(&self) -> &[BuiltinEntry<'a>] {
        &self.entries
    }

    /// The module names, each once, in the order they first appear.
    #[must_use]
    pub fn modules(&self) -> Vec<&'a [u8]> {
        let mut seen = BTreeSet::new();
        self.entries
            .iter()
            .map(|e| e.module)
            .filter(|m| seen.insert(*m))
            .collect()
    }

    /// The strings of one module as a [`ModInfo`], so the typed accessors work on them; `None` when the file has none.
    /// The name is compared exactly as written. It is the prefix of each string, so [`ModInfo::name`] has a value only
    /// if the file also carries a `name=` string for the module.
    #[must_use]
    pub fn module(&self, name: &str) -> Option<ModInfo<'a>> {
        let entries: Vec<_> = self
            .entries
            .iter()
            .filter(|e| e.module == name.as_bytes())
            .map(|e| e.entry)
            .collect();
        (!entries.is_empty()).then(|| ModInfo::from_entries(entries))
    }
}

/// Parses `modules.builtin`: one module path per line, such as `kernel/fs/ext4/ext4.ko`. Blank lines are skipped.
///
/// # Errors
///
/// [`Error::BadLine`] for a line that does not start with an ASCII letter. `depmod` logs such a line and goes on; this
/// reader refuses the file so that the caller notices.
pub fn parse_builtin(text: &str) -> Result<Vec<&str>> {
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        match line.bytes().next() {
            None => {}
            Some(b) if b.is_ascii_alphabetic() => out.push(line),
            Some(_) => return Err(Error::BadLine(i + 1, "not a module path")),
        }
    }
    Ok(out)
}

/// The module name of a path as `depmod` and `modprobe` derive it: the file name up to its first `.`, with `-`
/// replaced by `_`.
#[must_use]
pub fn module_name(path: &str) -> String {
    let file = path.rsplit('/').next().unwrap_or(path);
    let stem = file.split('.').next().unwrap_or(file);
    stem.replace('-', "_")
}
