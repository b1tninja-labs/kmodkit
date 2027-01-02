//! `.modinfo`: NUL-separated `tag=value` strings (`docs/facts-modules.md` §2).

use crate::error::{Error, Result};

/// The most strings read from one `.modinfo`. The section size already bounds the count; this caps the work.
pub const MAX_ENTRIES: usize = 1 << 20;

/// One `tag=value` string; both parts are bytes because the kernel does not require UTF-8.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Entry<'a> {
    /// Everything before the first `=`.
    pub key: &'a [u8],
    /// Everything after it, up to the NUL.
    pub value: &'a [u8],
}

/// Takes the next string off `rest`, skipping the NULs ahead of it; the flag says whether a NUL ended it.
pub(crate) fn next_string<'a>(rest: &mut &'a [u8]) -> Option<(&'a [u8], bool)> {
    while let [0, tail @ ..] = *rest {
        *rest = tail;
    }
    if rest.is_empty() {
        return None;
    }
    let end = rest.iter().position(|&b| b == 0);
    let (s, next) = rest.split_at(end.unwrap_or(rest.len()));
    *rest = next;
    Some((s, end.is_some()))
}

/// The parsed `.modinfo` section.
///
/// The named accessors such as [`ModInfo::license`] give `None` when the tag is absent, and also when its value is not
/// UTF-8; [`ModInfo::get`] and [`ModInfo::all`] give the bytes.
///
/// ```
/// use kmodkit::ModInfo;
///
/// let info = ModInfo::parse(b"license=GPL\0depends=\0alias=a*\0alias=b*\0")?;
/// assert_eq!(info.license(), Some("GPL"));
/// assert_eq!(info.depends(), Some(vec![])); // present but empty
/// assert_eq!(info.aliases(), ["a*", "b*"]);
/// assert_eq!(info.vermagic(), None);
/// # Ok::<(), kmodkit::Error>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModInfo<'a> {
    entries: Vec<Entry<'a>>,
    /// Strings with no `=`, which the kernel's lookup can never match.
    pub without_equals: usize,
    /// True when the last string runs to the end of the section without a NUL (the kernel still examines it).
    pub unterminated_tail: bool,
}

impl<'a> ModInfo<'a> {
    /// Splits the section the way `module_next_tag_pair` walks it: strings end at a NUL and any run of NULs between
    /// strings is skipped.
    ///
    /// # Errors
    ///
    /// [`Error::TooLarge`] above [`MAX_ENTRIES`] strings.
    pub fn parse(section: &'a [u8]) -> Result<Self> {
        let mut entries = Vec::new();
        let mut without_equals = 0;
        let mut unterminated_tail = false;
        let mut rest = section;
        while let Some((s, terminated)) = next_string(&mut rest) {
            unterminated_tail = !terminated;
            match s.iter().position(|&b| b == b'=') {
                Some(eq) => {
                    if entries.len() >= MAX_ENTRIES {
                        return Err(Error::TooLarge("modinfo strings"));
                    }
                    entries.push(Entry {
                        key: &s[..eq],
                        value: &s[eq + 1..],
                    });
                }
                None => without_equals += 1,
            }
        }
        Ok(Self {
            entries,
            without_equals,
            unterminated_tail,
        })
    }

    /// The strings another reader has already split.
    pub(crate) fn from_entries(entries: Vec<Entry<'a>>) -> Self {
        Self {
            entries,
            without_equals: 0,
            unterminated_tail: false,
        }
    }

    /// Every entry in file order.
    #[must_use]
    pub fn entries(&self) -> &[Entry<'a>] {
        &self.entries
    }

    /// The first value of `key` (the kernel's `get_modinfo`).
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&'a [u8]> {
        self.all(key).next()
    }

    /// Every value of `key`, in file order (the kernel's `for_each_modinfo_entry`).
    pub fn all<'s>(&'s self, key: &'s str) -> impl Iterator<Item = &'a [u8]> + 's {
        self.entries
            .iter()
            .filter(move |e| e.key == key.as_bytes())
            .map(|e| e.value)
    }

    fn text(&self, key: &str) -> Option<&'a str> {
        self.get(key).and_then(|v| core::str::from_utf8(v).ok())
    }

    /// `name`.
    #[must_use]
    pub fn name(&self) -> Option<&'a str> {
        self.text("name")
    }

    /// `license`. Absent means the loader treats it as "unspecified".
    #[must_use]
    pub fn license(&self) -> Option<&'a str> {
        self.text("license")
    }

    /// `vermagic`.
    #[must_use]
    pub fn vermagic(&self) -> Option<&'a str> {
        self.text("vermagic")
    }

    /// `srcversion`.
    #[must_use]
    pub fn srcversion(&self) -> Option<&'a str> {
        self.text("srcversion")
    }

    /// `retpoline`.
    #[must_use]
    pub fn retpoline(&self) -> Option<&'a str> {
        self.text("retpoline")
    }

    /// The `depends` list split at commas; empty parts are dropped. `None` when the tag is absent.
    #[must_use]
    pub fn depends(&self) -> Option<Vec<&'a str>> {
        self.text("depends")
            .map(|s| s.split(',').filter(|p| !p.is_empty()).collect())
    }

    /// Every `alias` value that is UTF-8.
    #[must_use]
    pub fn aliases(&self) -> Vec<&'a str> {
        self.all("alias")
            .filter_map(|v| core::str::from_utf8(v).ok())
            .collect()
    }

    /// Every `import_ns` value (`MODULE_IMPORT_NS`) that is UTF-8.
    #[must_use]
    pub fn import_ns(&self) -> Vec<&'a str> {
        self.all("import_ns")
            .filter_map(|v| core::str::from_utf8(v).ok())
            .collect()
    }

    /// True when `intree` is present: the kernel only tests presence (`get_modinfo(info, "intree")`).
    #[must_use]
    pub fn intree(&self) -> bool {
        self.get("intree").is_some()
    }
}
