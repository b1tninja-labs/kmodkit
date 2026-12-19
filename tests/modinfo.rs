//! Rows `modinfo.parse`, `modinfo.typed`, `modinfo.hostile`.
#![allow(
    unknown_lints,
    clippy::assert_is_empty,
    clippy::cast_possible_truncation,
    clippy::doc_markdown
)]
mod common;
use common::modinfo;
use kmodkit::{Error, ModInfo};

#[test]
fn modinfo_parse() {
    for pad in [0, 1, 7] {
        let b = modinfo(
            &[
                ("license", "GPL"),
                ("alias", "pci:v1"),
                ("alias", "usb:v2=x"),
                ("name", "foo"),
            ],
            pad,
        );
        let m = ModInfo::parse(&b).unwrap();
        assert_eq!(m.entries().len(), 4);
        assert_eq!(m.get("license"), Some(&b"GPL"[..]));
        // the key ends at the first '=', the value keeps later ones
        assert_eq!(
            m.all("alias").collect::<Vec<_>>(),
            [&b"pci:v1"[..], &b"usb:v2=x"[..]]
        );
        assert_eq!(m.get("missing"), None);
        // a longer key sharing a prefix does not match
        assert_eq!(m.get("lic"), None);
        assert!(!m.unterminated_tail);
    }
    // leading NULs, a string without '=', and an unterminated last string
    let m = ModInfo::parse(b"\0\0junk\0a=b\0c=d").unwrap();
    assert_eq!(m.without_equals, 1);
    assert!(m.unterminated_tail);
    assert_eq!(m.get("c"), Some(&b"d"[..]));
    assert_eq!(ModInfo::parse(b"").unwrap().entries().len(), 0);
    assert_eq!(ModInfo::parse(&[0; 9]).unwrap().entries().len(), 0);
}

#[test]
fn modinfo_typed() {
    let b = modinfo(
        &[
            ("name", "nf"),
            ("license", "Dual BSD/GPL"),
            ("vermagic", "6.12.0 SMP"),
            ("depends", "a,,b"),
            ("srcversion", "ABC"),
            ("retpoline", "Y"),
            ("intree", "Y"),
            ("import_ns", "NS1"),
            ("import_ns", "NS2"),
            ("alias", "x"),
        ],
        0,
    );
    let m = ModInfo::parse(&b).unwrap();
    assert_eq!(m.name(), Some("nf"));
    assert_eq!(m.license(), Some("Dual BSD/GPL"));
    assert_eq!(m.vermagic(), Some("6.12.0 SMP"));
    assert_eq!(m.depends().unwrap(), ["a", "b"]);
    assert_eq!(m.srcversion(), Some("ABC"));
    assert_eq!(m.retpoline(), Some("Y"));
    assert!(m.intree());
    assert_eq!(m.import_ns(), ["NS1", "NS2"]);
    assert_eq!(m.aliases(), ["x"]);
    let dep = modinfo(&[("depends", "")], 0);
    let none = ModInfo::parse(&dep).unwrap();
    assert_eq!(none.depends().unwrap(), Vec::<&str>::new());
    assert!(!none.intree());
    assert_eq!(none.license(), None);
    // non UTF-8 values are kept as bytes and absent from the text accessors
    let raw = ModInfo::parse(b"license=\xff\xfe\0").unwrap();
    assert_eq!(raw.get("license"), Some(&b"\xff\xfe"[..]));
    assert_eq!(raw.license(), None);
}

#[test]
fn modinfo_hostile() {
    // a million-and-one strings is refused instead of allocated without bound
    let mut big = Vec::new();
    for _ in 0..=(1 << 20) {
        big.extend_from_slice(b"a=\0");
    }
    assert_eq!(
        ModInfo::parse(&big).unwrap_err(),
        Error::TooLarge("modinfo strings")
    );
    // every prefix and a pile of arbitrary bytes parse without panic
    let b = modinfo(&[("a", "b"), ("c", "d")], 3);
    for n in 0..=b.len() {
        let _ = ModInfo::parse(&b[..n]).unwrap();
    }
    let mut x: u32 = 0x1234_5678;
    for _ in 0..200 {
        let v: Vec<u8> = (0..64)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                (x & 0xff) as u8
            })
            .collect();
        let _ = ModInfo::parse(&v).unwrap();
    }
}
