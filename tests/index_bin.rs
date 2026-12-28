//! Rows `index.bin`, `index.wild`, `index.bin-hostile`. The emitter is written from `docs/facts-modules.md` §12 and
//! shares no code with the reader.
#![allow(
    unknown_lints,
    clippy::assert_is_empty,
    clippy::cast_possible_truncation,
    clippy::decimal_bitwise_operands,
    clippy::doc_markdown
)]

use std::collections::BTreeMap;

use kmodkit::Error;
use kmodkit::index::parse_dep;
use kmodkit::index_bin::{Index, Value, normalize_alias};

const PREFIX: u32 = 0x8000_0000;
const VALUES: u32 = 0x4000_0000;
const CHILDREN: u32 = 0x2000_0000;

/// One trie node per key byte; `write` compresses the chains.
#[derive(Default)]
struct Trie {
    children: BTreeMap<u8, Trie>,
    values: Vec<(u32, String)>,
}

impl Trie {
    fn insert(&mut self, key: &[u8], priority: u32, value: &str) {
        let mut node = self;
        for &c in key {
            node = node.children.entry(c).or_default();
        }
        node.values.push((priority, value.to_string()));
        node.values.sort_by_key(|v| v.0);
    }

    /// Appends this node and its subtree, returning its node word. A chain of single children becomes a prefix.
    fn write(&self, out: &mut Vec<u8>) -> u32 {
        let mut node = self;
        let mut prefix = Vec::new();
        while node.values.is_empty() && node.children.len() == 1 {
            let (&c, child) = node.children.iter().next().unwrap();
            prefix.push(c);
            node = child;
        }
        let mut word = out.len() as u32;
        if !prefix.is_empty() {
            word |= PREFIX;
            out.extend_from_slice(&prefix);
            out.push(0);
        }
        let mut slots = 0;
        let mut first = 0;
        if let (Some(&lo), Some(&hi)) = (node.children.keys().next(), node.children.keys().last()) {
            word |= CHILDREN;
            first = lo;
            out.push(lo);
            out.push(hi);
            slots = out.len();
            out.resize(slots + 4 * (usize::from(hi - lo) + 1), 0);
        }
        if !node.values.is_empty() {
            word |= VALUES;
            out.extend_from_slice(&(node.values.len() as u32).to_be_bytes());
            for (priority, value) in &node.values {
                out.extend_from_slice(&priority.to_be_bytes());
                out.extend_from_slice(value.as_bytes());
                out.push(0);
            }
        }
        for (&c, child) in &node.children {
            let w = child.write(out);
            let slot = slots + 4 * usize::from(c - first);
            out[slot..slot + 4].copy_from_slice(&w.to_be_bytes());
        }
        word
    }
}

fn header(root: u32) -> Vec<u8> {
    let mut out = Vec::new();
    for w in [0xB007_F457u32, 0x0002_0001, root] {
        out.extend_from_slice(&w.to_be_bytes());
    }
    out
}

fn emit(entries: &[(&str, u32, &str)]) -> Vec<u8> {
    let mut trie = Trie::default();
    for (k, p, v) in entries {
        trie.insert(k.as_bytes(), *p, v);
    }
    let mut out = header(0);
    let root = trie.write(&mut out);
    out[8..12].copy_from_slice(&root.to_be_bytes());
    out
}

/// A file whose root is the node `bytes`, placed at offset 12.
fn raw(flags: u32, bytes: &[u8]) -> Vec<u8> {
    let mut out = header(12 | flags);
    out.extend_from_slice(bytes);
    out
}

fn texts(values: &[Value<'_>]) -> Vec<String> {
    values
        .iter()
        .map(|v| String::from_utf8_lossy(v.value).into_owned())
        .collect()
}

fn get(data: &[u8], key: &str) -> Vec<String> {
    texts(&Index::parse(data).unwrap().get(key.as_bytes()).unwrap())
}

fn search(data: &[u8], key: &str) -> Vec<String> {
    texts(&Index::parse(data).unwrap().search(key.as_bytes()).unwrap())
}

#[test]
fn index_bin() {
    let line = "kernel/a.ko: kernel/b.ko";
    let data = emit(&[
        ("ask", 1, "one"),
        ("ate", 2, "two"),
        ("on", 3, "three"),
        ("once", 4, "four"),
        ("one", 5, "late"),
        ("one", 0, "early"),
        ("a_mod", 6, line),
        ("x*", 7, "starred"),
        ("builtin", 0, ""),
    ]);
    let index = Index::parse(&data).unwrap();
    assert_eq!(index.version(), (2, 1));
    for (key, value) in [
        ("ask", "one"),
        ("ate", "two"),
        ("on", "three"),
        ("once", "four"),
    ] {
        assert_eq!(get(&data, key), [value], "{key}");
    }
    assert_eq!(get(&data, "one"), ["early", "late"]);
    let v = index.get(b"one").unwrap();
    assert_eq!((v[0].priority, v[1].priority), (0, 5));
    for absent in [
        "", "a", "as", "asks", "o", "onc", "onces", "zzz", "xy", "a\0",
    ] {
        assert!(get(&data, absent).is_empty(), "{absent:?}");
    }
    // Stored wildcards are ordinary bytes to the exact lookup.
    assert_eq!(get(&data, "x*"), ["starred"]);
    assert_eq!(get(&data, "builtin"), [""]);
    let dep = index.get(b"a_mod").unwrap();
    let text = std::str::from_utf8(dep[0].value).unwrap();
    assert_eq!(parse_dep(text).unwrap()[0].deps, ["kernel/b.ko"]);

    // An index without keys: a root with no flags and no bytes.
    let empty = header(12);
    assert!(get(&empty, "a").is_empty() && search(&empty, "a").is_empty());
    assert_eq!(emit(&[]), empty);
    // A newer minor version is read, another major is not.
    let mut other = data.clone();
    other[7] = 9;
    assert_eq!(Index::parse(&other).unwrap().version(), (2, 9));
    other[5] = 3;
    assert_eq!(
        Index::parse(&other).unwrap_err(),
        Error::Invalid("index major version")
    );
    other[0] ^= 1;
    assert_eq!(
        Index::parse(&other).unwrap_err(),
        Error::BadMagic("depmod index")
    );
}

/// Whether the one pattern of an index matches `key`.
fn matched(pattern: &str, key: &str) -> bool {
    !search(&emit(&[(pattern, 0, "m")]), key).is_empty()
}

#[test]
fn index_wild() {
    let data = emit(&[
        ("pci:v00008086d*sv*", 3, "generic"),
        ("pci:v00008086d00001234sv*", 1, "exact_dev"),
        ("pci:v000010DEd*", 2, "other"),
        ("usb:v[0-4]p?", 4, "range"),
        ("symbol:foo", 5, "foo_mod"),
        ("fs_ext4", 6, "ext4"),
        ("*", 9, "catch_all"),
        ("?s_ext4", 8, "question"),
        ("[f]s_ext4", 7, "class"),
    ]);
    assert_eq!(
        search(&data, "pci:v00008086d00001234sv0000"),
        ["exact_dev", "generic", "catch_all"]
    );
    assert_eq!(
        search(&data, "pci:v00008086d00009999sv1"),
        ["generic", "catch_all"]
    );
    assert_eq!(search(&data, "symbol:foo"), ["foo_mod", "catch_all"]);
    assert_eq!(search(&data, "symbol:fo"), ["catch_all"]);
    assert_eq!(
        search(&data, "fs_ext4"),
        ["ext4", "class", "question", "catch_all"]
    );
    assert_eq!(search(&data, "usb:v3px"), ["range", "catch_all"]);
    assert_eq!(search(&data, "usb:v5px"), ["catch_all"]);
    // A wildcard in the key is an ordinary character, and no value is reported twice.
    assert_eq!(search(&data, "*"), ["catch_all"]);

    // POSIX pattern notation.
    for (pattern, key) in [
        ("a*", "a"),
        ("a*c", "abbbc"),
        ("a*b*c", "a_b_b_c"),
        ("*ab", "aab"),
        ("a?c", "a/c"),
        ("a*", "a.b/c"),
        ("a[bc]d", "acd"),
        ("a[!bc]d", "aed"),
        ("a[^bc]d", "aed"),
        ("a[]x]", "a]"),
        ("a[x-]", "a-"),
        ("a[-x]", "a-"),
        ("a[0-9A-F]", "aC"),
        ("a*\\?", "axx?"),
        ("a*[\\]]", "a]"),
        ("a[b", "a[b"),
        ("*[", "xx["),
        ("a**", "a"),
        // an escaped member followed by more members
        ("*xx[\\]y]", "xxy"),
        // the negation mark is not itself a member, and a `]` right after it is
        ("a[!b]", "a!"),
        ("a[^b]", "a^"),
        ("a[!]]", "ax"),
        // a `[` that opens no class is an ordinary member
        ("a[[x]", "a["),
    ] {
        assert!(matched(pattern, key), "{pattern} {key}");
    }
    for (pattern, key) in [
        ("a*c", "abbbd"),
        ("a?", "a"),
        ("a?", "abc"),
        ("a[bc]d", "aed"),
        ("a[!bc]d", "abd"),
        ("a[0-9]", "aa"),
        ("a*\\?", "axx"),
        // Ahead of the first wildcard byte a backslash is a byte of the key, not an escape.
        ("a\\*", "a*"),
        ("a[b", "ab"),
        ("a*\\", "a\\"),
        ("a*b", "a"),
        ("ab*", "a"),
        ("abc*", "abd"),
        ("abc*", "ab"),
        ("a[!]]", "a]"),
    ] {
        assert!(!matched(pattern, key), "{pattern} {key}");
    }
    for class in ["a[[:digit:]]", "a[x[.y.]]", "a[[=e=]]"] {
        let data = emit(&[(class, 0, "m")]);
        assert_eq!(
            Index::parse(&data).unwrap().search(b"a1").unwrap_err(),
            Error::Invalid("character class in an index pattern"),
            "{class}"
        );
    }

    assert_eq!(normalize_alias("fs-ext4").unwrap(), "fs_ext4");
    assert_eq!(normalize_alias("a-[0-9]-b").unwrap(), "a_[0-9]_b");
    for bad in ["a]", "a[b", "a[b]]"] {
        assert!(
            matches!(normalize_alias(bad), Err(Error::Invalid(_))),
            "{bad}"
        );
    }
    assert!(normalize_alias(&"a".repeat(4095)).is_ok());
    assert_eq!(
        normalize_alias(&"a".repeat(4096)).unwrap_err(),
        Error::TooLarge("alias")
    );
}

/// Opens and runs both lookups; any result but a panic or a hang is acceptable.
fn exercise(data: &[u8]) {
    if let Ok(i) = Index::parse(data) {
        for key in ["", "one", "once", "pci:v1d2", "usb:v3px", "a*", "zz"] {
            let _ = i.get(key.as_bytes());
            let _ = i.search(key.as_bytes());
        }
    }
}

#[test]
fn index_bin_hostile() {
    let data = emit(&[
        ("one", 1, "a"),
        ("once", 2, "b"),
        ("pci:v1d*", 3, "c"),
        ("usb:v[0-4]p?", 4, "d"),
        ("*", 5, "e"),
    ]);
    for n in 0..data.len() {
        exercise(&data[..n]);
    }
    for i in 0..data.len() {
        for v in [
            0, 1, 12, 0x20, b'*', b'[', 0x7F, 0x80, 0xC0, 0xE0, 0xF0, 0xFF,
        ] {
            let mut d = data.clone();
            d[i] = v;
            exercise(&d);
        }
        for bit in 0..8 {
            let mut d = data.clone();
            d[i] ^= 1 << bit;
            exercise(&d);
        }
    }

    let open = |d: &[u8]| Index::parse(d).map(|_| ()).unwrap_err();
    for offset in [0, 11, 13, 0x0FFF_FFFF] {
        assert_eq!(
            open(&header(offset)),
            Error::Invalid("index node offset"),
            "{offset}"
        );
    }
    let range = Error::Invalid("index child range");
    assert_eq!(open(&raw(CHILDREN, &[b'b', b'a', 0, 0, 0, 0])), range);
    assert_eq!(open(&raw(CHILDREN, &[b'a', 128])), range);
    assert_eq!(
        open(&raw(CHILDREN, b"ab\0\0\0\0\0\0\0")),
        Error::Truncated("index children")
    );
    assert_eq!(open(&raw(PREFIX, b"abc")), Error::Truncated("index string"));
    let mut long = vec![b'a'; 4097];
    long.push(0);
    assert_eq!(open(&raw(PREFIX, &long)), Error::TooLarge("index string"));
    assert!(Index::parse(&raw(PREFIX, &long[1..])).is_ok());

    // A count far above what follows.
    let counted = raw(VALUES, &[0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 1, b'v', 0]);
    let i = Index::parse(&counted).unwrap();
    assert_eq!(i.get(b"").unwrap_err(), Error::Truncated("index priority"));
    // More values than a lookup returns.
    let mut many = 65_537u32.to_be_bytes().to_vec();
    many.extend([0; 5].repeat(65_537));
    let many = raw(VALUES, &many);
    assert_eq!(
        Index::parse(&many).unwrap().get(b"").unwrap_err(),
        Error::TooLarge("index values")
    );
    let big = emit(&[("k", 0, &"v".repeat((1 << 16) + 1))]);
    assert_eq!(
        Index::parse(&big).unwrap().get(b"k").unwrap_err(),
        Error::TooLarge("index string")
    );
    let long_key = vec![b'a'; 4097];
    let i = Index::parse(&data).unwrap();
    assert_eq!(i.get(&long_key).unwrap_err(), Error::TooLarge("index key"));
    assert_eq!(
        i.search(&long_key).unwrap_err(),
        Error::TooLarge("index key")
    );
}

/// A root with a child word pointing back at it in every slot from `first` to `last`.
fn own(first: u8, last: u8) -> Vec<u8> {
    let mut node = vec![first, last];
    for _ in first..=last {
        node.extend_from_slice(&(12 | CHILDREN).to_be_bytes());
    }
    raw(CHILDREN, &node)
}

#[test]
fn index_bin_cycles() {
    // The root is its own child under 'a' (and, below, under '*').
    let cycle = own(b'a', b'a');
    let i = Index::parse(&cycle).unwrap();
    assert!(i.get(b"aaaa").unwrap().is_empty());
    assert!(i.search(b"aaaa").unwrap().is_empty());
    let star = own(b'*', b'*');
    let i = Index::parse(&star).unwrap();
    assert!(i.get(b"**").unwrap().is_empty());
    assert_eq!(
        i.search(b"x").unwrap_err(),
        Error::TooLarge("index pattern")
    );

    // Every slot from '*' up points back at the root: breadth as well as depth.
    let wide = own(b'*', 127);
    assert!(matches!(
        Index::parse(&wide).unwrap().search(b"x"),
        Err(Error::TooLarge(_))
    ));

    // All 127 slots, so half a million siblings are pending along the path; the walk must not queue them.
    let widest = own(1, 127);
    assert_eq!(
        Index::parse(&widest).unwrap().search(b"x").unwrap_err(),
        Error::TooLarge("index pattern")
    );

    // Twenty-four levels, both children of each being the next one: no cycle, 2^24 paths.
    let mut shared = header(12 | CHILDREN);
    let size = 2 + 2 * 4;
    for level in 0..24u32 {
        let next = (12 + (level + 1) * size) | CHILDREN;
        shared.extend_from_slice(b"*+");
        for _ in 0..2 {
            shared.extend_from_slice(&next.to_be_bytes());
        }
    }
    shared.extend_from_slice(&[b'a', b'a', 0, 0, 0, 0]);
    assert_eq!(
        Index::parse(&shared).unwrap().search(b"x").unwrap_err(),
        Error::TooLarge("index nodes visited")
    );

    // Matching cost above the budget: long patterns that backtrack over a long key.
    let pattern = format!("*{}b", "a".repeat(1000));
    let slow: Vec<String> = (0..64).map(|n| format!("{pattern}{n:02}")).collect();
    let entries: Vec<(&str, u32, &str)> = slow.iter().map(|k| (k.as_str(), 0, "m")).collect();
    let data = emit(&entries);
    assert_eq!(
        Index::parse(&data)
            .unwrap()
            .search(&[b'a'; 4096])
            .unwrap_err(),
        Error::TooLarge("index lookup work")
    );
}

/// The first four orders and the `[` case were measured on kmod 34.4 (`depmod` and `modprobe -R`, 2026-12-16), the rest follow
/// `add_value` in `libkmod-index.c`: ties of
/// equal priority come out last found first, children before a node's own values, and a wildcard byte in the key is
/// also followed as an ordinary edge.
#[test]
fn index_wild_order() {
    let at_zero =
        |pairs: &[(&str, &str)]| emit(&pairs.iter().map(|&(k, v)| (k, 0, v)).collect::<Vec<_>>());
    let data = at_zero(&[("k*", "A"), ("k*z", "B"), ("*", "F")]);
    assert_eq!(search(&data, "kz"), ["A", "B", "F"]);
    let data = at_zero(&[("m*a", "C"), ("m*b", "D"), ("m*?", "E"), ("*", "F")]);
    assert_eq!(search(&data, "ma"), ["C", "E", "F"]);
    // Several values under one key, and priorities ahead of ties.
    let data = emit(&[("fb-*x", 0, "p"), ("fb-*x", 0, "q"), ("fb-*x", 0, "r")]);
    assert_eq!(search(&data, "fb-ax"), ["r", "q", "p"]);
    let data = emit(&[("a*", 1, "late"), ("*", 0, "early"), ("a?", 1, "tie")]);
    assert_eq!(search(&data, "ab"), ["early", "tie", "late"]);
    // A key holding `[` reaches the stored key that holds it.
    let data = at_zero(&[("x[ab]", "M1"), ("xy", "M2")]);
    assert_eq!(search(&data, "x[ab]"), ["M1"]);
    assert_eq!(search(&data, "xa"), ["M1"]);
    // A value reached by two routes is reported once.
    let data = at_zero(&[("k*", "A")]);
    assert_eq!(search(&data, "k*"), ["A"]);
}

/// Each length cap admits its own value.
#[test]
fn index_bin_length_caps_are_inclusive() {
    let key = vec![b'a'; 4096];
    let data = emit(&[("one", 0, "m")]);
    assert!(Index::parse(&data).unwrap().get(&key).unwrap().is_empty());
    // a string that ends the file unterminated at exactly the cap is truncated, not too long
    assert_eq!(
        Index::parse(&raw(PREFIX, &key)).unwrap_err(),
        Error::Truncated("index string")
    );
    // Written as single nodes: the trie builder recurses once per key byte, too deep for a test thread.
    let value = [0, 0, 0, 1, 0, 0, 0, 0, b'm', 0];
    let mut node = format!("*{}", "a".repeat(4095)).into_bytes();
    node.push(0);
    node.extend_from_slice(&value);
    assert_eq!(
        search(&raw(PREFIX | VALUES, &node), &"a".repeat(4095)),
        ["m"]
    );
    // two nodes whose pattern passes the cap without ever being exactly that long
    let mut node = format!("*{}", "a".repeat(4000)).into_bytes();
    node.push(0);
    node.extend_from_slice(b"aa");
    let child = 12 + node.len() + 4;
    node.extend_from_slice(&(child as u32 | PREFIX).to_be_bytes());
    node.extend_from_slice(&[b'a'; 200]);
    node.push(0);
    assert_eq!(
        Index::parse(&raw(PREFIX | CHILDREN, &node))
            .unwrap()
            .search(b"x")
            .unwrap_err(),
        Error::TooLarge("index pattern")
    );
}
