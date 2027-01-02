//! The binary indexes `depmod` writes (`docs/facts-modules.md` §12): `modules.dep.bin`, `modules.alias.bin`,
//! `modules.symbols.bin` and the two builtin ones, which share one trie format.
//!
//! kmod calls the format unstable; this reader follows kmod v34.4 and refuses other major versions. The file is
//! untrusted: every offset is checked when it is followed, keys and strings are capped, and each lookup has a budget, so
//! a trie with cycles or shared subtrees ends in [`Error::TooLarge`]. Nothing outside the nodes a lookup touches is
//! read or validated.
//!
//! [`Index::get`] is what `modprobe` uses on the dependency and builtin-name indexes, [`Index::search`] on the alias,
//! symbol and builtin-alias indexes.
//!
//! | Index | Method | Key | Value |
//! |---|---|---|---|
//! | `modules.alias.bin`, `modules.builtin.alias.bin` | `search` | [`normalize_alias`] of the alias | module name |
//! | `modules.symbols.bin` | `search` | `symbol:<name>`, not normalised | module name |
//! | `modules.dep.bin` | `get` | module name, `_` for `-` | the module's `modules.dep` line |
//! | `modules.builtin.bin` | `get` | module name, `_` for `-` | empty |
//!
//! An absent key gives an empty list, so a key spelled wrongly looks the same as one that is not there.

use crate::bytes::{Endian, slice, u32_e};
use crate::error::{Error, Result};

/// The first word of every index.
const MAGIC: u32 = 0xB007_F457;
/// The only major version read.
const MAJOR: u32 = 2;
/// Size of the magic, version and root words.
const HEADER: usize = 12;
/// Flag bits of a node word.
const HAS_PREFIX: u32 = 0x8000_0000;
const HAS_VALUES: u32 = 0x4000_0000;
const HAS_CHILDREN: u32 = 0x2000_0000;
/// Offset bits of a node word.
const OFFSET: u32 = 0x0FFF_FFFF;
/// Child bytes are below this.
const CHILD_LIMIT: u8 = 128;
/// The bytes that make a stored key a pattern.
const WILD: [u8; 3] = *b"*?[";

/// The longest key looked up, stored pattern assembled or alias normalised.
pub const MAX_KEY: usize = 4096;
/// The longest stored value.
pub const MAX_VALUE: usize = 1 << 16;
/// The most values one lookup returns.
pub const MAX_MATCHES: usize = 1 << 16;
/// The most nodes one lookup queues or reads.
pub const MAX_NODES: usize = 1 << 20;
/// The most string bytes scanned and pattern-matching steps taken by one lookup.
pub const MAX_WORK: usize = 1 << 26;

/// One value stored under a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Value<'a> {
    /// Lower comes first; `depmod` writes the module's index in its directory scan (always 0 for built-in aliases).
    pub priority: u32,
    /// A module name, a `modules.dep` line, or empty, depending on the index.
    pub value: &'a [u8],
}

/// An opened index, over the bytes of a whole `.bin` file.
///
/// ```no_run
/// use kmodkit::index_bin::{Index, normalize_alias};
///
/// let bytes = std::fs::read("modules.alias.bin")?;
/// let key = normalize_alias("usb:v1D6Bp0002d0606dc09dsc00dp01ic09isc00ip00in00")?;
/// for found in Index::parse(&bytes)?.search(key.as_bytes())? {
///     println!("{}", String::from_utf8_lossy(found.value));
/// }
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone, Copy)]
pub struct Index<'a> {
    data: &'a [u8],
    root: u32,
    version: u32,
}

#[derive(Clone, Copy)]
struct Node<'a> {
    prefix: &'a [u8],
    first: u8,
    /// Four bytes per child slot, starting at byte `first`.
    children: &'a [u8],
    values: u32,
    values_at: usize,
}

impl Node<'_> {
    /// The node word for `byte`, if the slot exists and is not empty.
    fn child(&self, byte: u8) -> Option<u32> {
        let at = usize::from(byte.checked_sub(self.first)?) * 4;
        let word = u32::from_be_bytes(self.children.get(at..at + 4)?.try_into().ok()?);
        (word & OFFSET != 0).then_some(word)
    }
}

#[derive(Default)]
struct Budget {
    nodes: usize,
    work: usize,
}

impl Budget {
    fn node(&mut self) -> Result<()> {
        self.nodes += 1;
        if self.nodes > MAX_NODES {
            return Err(Error::TooLarge("index nodes visited"));
        }
        Ok(())
    }

    fn work(&mut self, n: usize) -> Result<()> {
        self.work = self.work.saturating_add(n);
        if self.work > MAX_WORK {
            return Err(Error::TooLarge("index lookup work"));
        }
        Ok(())
    }
}

impl<'a> Index<'a> {
    /// Checks the header and the root node.
    ///
    /// # Errors
    ///
    /// [`Error::Truncated`], [`Error::BadMagic`], [`Error::Invalid`] for another major version or a bad root, or
    /// [`Error::TooLarge`] for a root prefix above [`MAX_KEY`].
    pub fn parse(data: &'a [u8]) -> Result<Self> {
        if u32_e(data, 0, Endian::Big, "index header")? != MAGIC {
            return Err(Error::BadMagic("depmod index"));
        }
        let version = u32_e(data, 4, Endian::Big, "index header")?;
        if version >> 16 != MAJOR {
            return Err(Error::Invalid("index major version"));
        }
        let root = u32_e(data, 8, Endian::Big, "index header")?;
        let index = Self {
            data,
            root,
            version,
        };
        index.node(root, &mut Budget::default())?;
        Ok(index)
    }

    /// Major and minor version.
    #[must_use]
    pub fn version(&self) -> (u16, u16) {
        let [a, b, c, d] = self.version.to_be_bytes();
        (u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d]))
    }

    /// A NUL-terminated string at `at`, at most `cap` bytes long, and the offset after its NUL.
    fn string(&self, at: usize, cap: usize, budget: &mut Budget) -> Result<(&'a [u8], usize)> {
        let rest = self
            .data
            .get(at..)
            .ok_or(Error::Truncated("index string"))?;
        let window = &rest[..rest.len().min(cap + 1)];
        let Some(n) = window.iter().position(|&b| b == 0) else {
            return Err(if rest.len() > cap {
                Error::TooLarge("index string")
            } else {
                Error::Truncated("index string")
            });
        };
        budget.work(n + 1)?;
        Ok((&rest[..n], at + n + 1))
    }

    /// The node a word points at.
    fn node(&self, word: u32, budget: &mut Budget) -> Result<Node<'a>> {
        let mut at = (word & OFFSET) as usize;
        if at < HEADER || at > self.data.len() {
            return Err(Error::Invalid("index node offset"));
        }
        let mut node = Node {
            prefix: &[],
            first: 0,
            children: &[],
            values: 0,
            values_at: 0,
        };
        if word & HAS_PREFIX != 0 {
            (node.prefix, at) = self.string(at, MAX_KEY, budget)?;
        }
        if word & HAS_CHILDREN != 0 {
            let range = slice(self.data, at as u64, 2, "index child range")?;
            let (first, last) = (range[0], range[1]);
            if first > last || last >= CHILD_LIMIT {
                return Err(Error::Invalid("index child range"));
            }
            let size = (usize::from(last - first) + 1) * 4;
            node.first = first;
            node.children = slice(self.data, at as u64 + 2, size as u64, "index children")?;
            at += 2 + size;
        }
        if word & HAS_VALUES != 0 {
            node.values = u32_e(self.data, at as u64, Endian::Big, "index value count")?;
            node.values_at = at + 4;
        }
        Ok(node)
    }

    fn collect(
        &self,
        node: &Node<'a>,
        out: &mut Vec<Value<'a>>,
        budget: &mut Budget,
    ) -> Result<()> {
        let mut at = node.values_at;
        for _ in 0..node.values {
            if out.len() >= MAX_MATCHES {
                return Err(Error::TooLarge("index values"));
            }
            let priority = u32_e(self.data, at as u64, Endian::Big, "index priority")?;
            let (value, next) = self.string(at + 4, MAX_VALUE, budget)?;
            out.push(Value { priority, value });
            at = next;
        }
        Ok(())
    }

    /// The values stored under exactly `key`, in file order (kmod takes the first). Stored `*`, `?` and `[` are
    /// ordinary bytes here. An absent key gives an empty list.
    ///
    /// # Errors
    ///
    /// [`Error::TooLarge`] for a key above [`MAX_KEY`], and any error of a node on the way.
    pub fn get(&self, key: &[u8]) -> Result<Vec<Value<'a>>> {
        if key.len() > MAX_KEY {
            return Err(Error::TooLarge("index key"));
        }
        let mut out = Vec::new();
        let budget = &mut Budget::default();
        let mut rest = key;
        let mut word = self.root;
        // Every turn removes at least one byte of the key, so a cycle cannot keep this going.
        loop {
            budget.node()?;
            let node = self.node(word, budget)?;
            let Some(after) = rest.strip_prefix(node.prefix) else {
                break;
            };
            let Some((&byte, tail)) = after.split_first() else {
                self.collect(&node, &mut out, budget)?;
                break;
            };
            let Some(child) = node.child(byte) else {
                break;
            };
            (word, rest) = (child, tail);
        }
        Ok(out)
    }

    /// The values of every stored key that matches `key` when the stored key is read as a shell pattern (POSIX XCU
    /// 2.14, no `fnmatch` flags: `/` and `.` are ordinary). `key` itself is literal. The result is sorted by priority; as in kmod,
    /// equal priorities come out last found first (a node's children, lowest byte first, are searched before its own
    /// values).
    ///
    /// # Errors
    ///
    /// [`Error::TooLarge`] when a cap is passed (a cycle can do that), [`Error::Invalid`] for a character class,
    /// collating symbol or equivalence class in a stored pattern, and any error of a node on the way.
    pub fn search(&self, key: &[u8]) -> Result<Vec<Value<'a>>> {
        if key.len() > MAX_KEY {
            return Err(Error::TooLarge("index key"));
        }
        let mut out = Vec::new();
        let budget = &mut Budget::default();
        let mut rest = key;
        budget.node()?;
        let mut node = self.node(self.root, budget)?;
        // Every turn that goes on removes at least one byte of the key.
        loop {
            if let Some(at) = node.prefix.iter().position(|b| WILD.contains(b)) {
                if let Some(tail) = rest.strip_prefix(&node.prefix[..at]) {
                    let pattern = node.prefix[at..].to_vec();
                    self.patterns(node, pattern, tail, &mut out, budget)?;
                }
                break;
            }
            let Some(after) = rest.strip_prefix(node.prefix) else {
                break;
            };
            rest = after;
            for byte in WILD {
                if let Some(word) = node.child(byte) {
                    budget.node()?;
                    let child = self.node(word, budget)?;
                    let mut pattern = vec![byte];
                    pattern.extend_from_slice(child.prefix);
                    self.patterns(child, pattern, rest, &mut out, budget)?;
                }
            }
            let Some((&byte, tail)) = rest.split_first() else {
                self.collect(&node, &mut out, budget)?;
                break;
            };
            // A wildcard byte in the key is also an ordinary edge, as in kmod, though its subtree was just searched.
            let Some(word) = node.child(byte) else {
                break;
            };
            rest = tail;
            budget.node()?;
            node = self.node(word, budget)?;
        }
        // A value reached twice (a wildcard byte in the key) is reported once.
        let mut seen = std::collections::HashSet::new();
        out.retain(|v| seen.insert((v.value.as_ptr() as usize, v.value.len())));
        // kmod puts each value before the stored ones of equal priority: ties come out in reverse order.
        out.reverse();
        out.sort_by_key(|v| v.priority);
        Ok(out)
    }

    /// Every key at and below `top`: `pattern` is the part of its key from the first wildcard on, matched against
    /// `tail`. Depth first with an explicit stack, children (lowest byte first) before the node's own values, as kmod
    /// finds them; the pattern grows by a byte or more per level, so [`MAX_KEY`] bounds the depth, and the budget bounds
    /// the number of nodes.
    fn patterns(
        &self,
        top: Node<'a>,
        mut pattern: Vec<u8>,
        tail: &[u8],
        out: &mut Vec<Value<'a>>,
        budget: &mut Budget,
    ) -> Result<()> {
        /// One node on the path from `top`: its pattern length and the lowest child byte not yet visited.
        struct Frame<'a> {
            node: Node<'a>,
            len: usize,
            next: u8,
        }
        // No key holds a NUL, so byte 0 is never followed.
        let enter = |node, pattern: &[u8]| {
            if pattern.len() > MAX_KEY {
                return Err(Error::TooLarge("index pattern"));
            }
            Ok(Frame {
                node,
                len: pattern.len(),
                next: 1,
            })
        };
        // The stack holds the current path only, never the siblings still to come: a small cyclic file with 127
        // children per node would otherwise queue half a million of them.
        let mut stack = vec![enter(top, &pattern)?];
        while let Some(frame) = stack.last_mut() {
            pattern.truncate(frame.len);
            let node = frame.node;
            let child = (frame.next..CHILD_LIMIT).find_map(|b| node.child(b).map(|word| (b, word)));
            if let Some((byte, word)) = child {
                frame.next = byte + 1;
                budget.node()?;
                let node = self.node(word, budget)?;
                pattern.push(byte);
                pattern.extend_from_slice(node.prefix);
                stack.push(enter(node, &pattern)?);
                // Each level adds a byte or more to the pattern.
                debug_assert!(stack.len() <= MAX_KEY + 1);
            } else {
                stack.pop();
                if node.values > 0 && matches(&pattern, tail, budget)? {
                    self.collect(&node, out, budget)?;
                }
            }
        }
        Ok(())
    }
}

/// [`matches`] for a caller with its own budget: the steps taken are added to `spent`.
pub(crate) fn fnmatch(pattern: &[u8], text: &[u8], spent: &mut u64) -> Result<bool> {
    let mut budget = Budget::default();
    let hit = matches(pattern, text, &mut budget);
    *spent = spent.saturating_add(budget.work as u64);
    hit
}

/// `fnmatch` with no flags in the POSIX locale. It backtracks to the last `*` only, so the cost is at most the product of
/// the two lengths (times a bracket's length), and every step is charged.
fn matches(pattern: &[u8], text: &[u8], budget: &mut Budget) -> Result<bool> {
    // The trailing-star check below reads the pattern even when `text` is empty.
    budget.work(pattern.len())?;
    let (mut p, mut t) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        budget.work(1)?;
        if pattern.get(p) == Some(&b'*') {
            p += 1;
            star = Some((p, t));
        } else if let Some(next) = one(pattern, p, text[t], budget)? {
            p = next;
            t += 1;
        } else if let Some((after, from)) = star {
            star = Some((after, from + 1));
            (p, t) = (after, from + 1);
        } else {
            return Ok(false);
        }
    }
    Ok(pattern[p..].iter().all(|&b| b == b'*'))
}

/// Matches the single-character pattern at `p` against `c`, giving the position after it.
fn one(pattern: &[u8], p: usize, c: u8, budget: &mut Budget) -> Result<Option<usize>> {
    Ok(match pattern.get(p) {
        None => None,
        Some(b'?') => Some(p + 1),
        // A trailing backslash is unspecified by POSIX; here it matches nothing.
        Some(b'\\') => (pattern.get(p + 1) == Some(&c)).then_some(p + 2),
        Some(b'[') => match bracket(pattern, p, c, budget)? {
            Some((end, hit)) => hit.then_some(end),
            None => (c == b'[').then_some(p + 1),
        },
        Some(&b) => (b == c).then_some(p + 1),
    })
}

/// A possibly escaped byte of a bracket expression and the position after it.
fn member(pattern: &[u8], at: usize) -> Option<(u8, usize)> {
    match *pattern.get(at)? {
        b'\\' => Some((*pattern.get(at + 1)?, at + 2)),
        b => Some((b, at + 1)),
    }
}

/// The bracket expression opening at `p`: the position after its `]` and whether `c` is in it. `None` when there is no
/// closing `]`, so the `[` is an ordinary character. POSIX leaves a leading `^` unspecified; it negates here like `!`.
fn bracket(pattern: &[u8], p: usize, c: u8, budget: &mut Budget) -> Result<Option<(usize, bool)>> {
    let mut at = p + 1;
    let negated = matches!(pattern.get(at), Some(b'!' | b'^'));
    if negated {
        at += 1;
    }
    let start = at;
    let mut hit = false;
    loop {
        budget.work(1)?;
        match pattern.get(at) {
            None => return Ok(None),
            Some(b']') if at > start => return Ok(Some((at + 1, hit != negated))),
            Some(b'[') if matches!(pattern.get(at + 1), Some(b':' | b'.' | b'=')) => {
                return Err(Error::Invalid("character class in an index pattern"));
            }
            Some(_) => {}
        }
        let Some((low, mut next)) = member(pattern, at) else {
            return Ok(None);
        };
        let mut high = low;
        if pattern.get(next) == Some(&b'-') && !matches!(pattern.get(next + 1), None | Some(b']')) {
            let Some((end, after)) = member(pattern, next + 1) else {
                return Ok(None);
            };
            (high, next) = (end, after);
        }
        hit |= (low..=high).contains(&c);
        at = next;
    }
}

/// Spells an alias the way `depmod` stores it and `modprobe` asks for it: `-` becomes `_` except inside `[...]`.
/// Nothing is trimmed: remove the newline of a sysfs `modalias` file first.
///
/// ```
/// use kmodkit::index_bin::normalize_alias;
///
/// assert_eq!(normalize_alias("fs-ext4")?, "fs_ext4");
/// assert_eq!(normalize_alias("x-[0-9]")?, "x_[0-9]");
/// # Ok::<(), kmodkit::Error>(())
/// ```
///
/// # Errors
///
/// [`Error::Invalid`] for a `]` without a `[` or a `[` without a `]`, [`Error::TooLarge`] from [`MAX_KEY`] bytes up (kmod
/// instead cuts the alias at 4095 bytes and carries on).
pub fn normalize_alias(alias: &str) -> Result<String> {
    if alias.len() >= MAX_KEY {
        return Err(Error::TooLarge("alias"));
    }
    let mut out = String::with_capacity(alias.len());
    let mut inside = false;
    for c in alias.chars() {
        match c {
            ']' if !inside => return Err(Error::Invalid("unmatched ']' in alias")),
            ']' => inside = false,
            '[' => inside = true,
            '-' if !inside => {
                out.push('_');
                continue;
            }
            _ => {}
        }
        out.push(c);
    }
    if inside {
        return Err(Error::Invalid("unmatched '[' in alias"));
    }
    Ok(out)
}
