//! Rows `versions.basic`, `versions.extended`, `versions.hostile`.
#![allow(
    unknown_lints,
    clippy::assert_is_empty,
    clippy::cast_possible_truncation,
    clippy::doc_markdown
)]
mod common;
use common::*;
use kmodkit::versions::{ENTRY_SIZE, parse_extended};
use kmodkit::{Class, Endian, Error, Versions};

fn cls(f: Fmt) -> Class {
    if f.elf32 { Class::Elf32 } else { Class::Elf64 }
}
fn end(f: Fmt) -> Endian {
    if f.big { Endian::Big } else { Endian::Little }
}

#[test]
fn versions_basic() {
    assert_eq!(ENTRY_SIZE, 64);
    for f in ALL {
        let b = versions(f, &[(0xdead_beef, "printk"), (1, "module_layout"), (0, "")]);
        assert_eq!(b.len(), 192);
        let v = Versions::parse(&b, cls(f), end(f)).unwrap();
        assert_eq!(v.entries.len(), 3);
        assert_eq!(v.entries[0].crc(), Some(0xdead_beef));
        assert_eq!(v.entries[0].name, b"printk");
        assert_eq!(v.entries[1].name, b"module_layout");
        assert_eq!(v.entries[2].name, b"");
        assert!(!v.entries[0].unterminated);
        assert_eq!(v.trailing, 0);
        assert_eq!(v.find(b"module_layout").unwrap().crc_word, 1);
        assert!(v.find(b"nope").is_none());
    }
    // the name field is 56 bytes on a 64-bit class and 60 on a 32-bit one: the longest name leaves room for its NUL
    for f in ALL {
        let room = 64 - f.word();
        let name = "n".repeat(room - 1);
        let b = versions(f, &[(5, &name)]);
        let v = Versions::parse(&b, cls(f), end(f)).unwrap();
        assert_eq!(v.entries[0].name, name.as_bytes());
        assert!(!v.entries[0].unterminated);
    }
    // a name field with no NUL is reported, and keeps all its bytes
    let f = ALL[0];
    let mut b = versions(f, &[(5, "x")]);
    for byte in &mut b[8..64] {
        *byte = b'z';
    }
    let v = Versions::parse(&b, Class::Elf64, Endian::Little).unwrap();
    assert!(v.entries[0].unterminated);
    assert_eq!(v.entries[0].name.len(), 56);
    // a crc word wider than 32 bits is kept and has no 32-bit value
    let b = versions(f, &[(0x1_0000_0001, "wide")]);
    let v = Versions::parse(&b, Class::Elf64, Endian::Little).unwrap();
    assert_eq!(v.entries[0].crc_word, 0x1_0000_0001);
    assert_eq!(v.entries[0].crc(), None);
    // trailing bytes after the last whole entry are counted and ignored, as the loader's division does
    let mut b = versions(f, &[(5, "x")]);
    b.extend_from_slice(&[1; 10]);
    let v = Versions::parse(&b, Class::Elf64, Endian::Little).unwrap();
    assert_eq!((v.entries.len(), v.trailing), (1, 10));
}

#[test]
fn versions_extended() {
    for f in ALL {
        let long = "a_very_long_symbol_name_that_does_not_fit_in_the_basic_name_field_of_a_modversion_entry";
        let crcs = ext_crcs(f, &[0x11, 0x22, 0xffff_ffff]);
        let names = ext_names(&["short", long, "last"]);
        let e = parse_extended(&crcs, &names, end(f)).unwrap();
        assert_eq!(e.len(), 3);
        assert_eq!((e[0].crc, e[0].name), (0x11, &b"short"[..]));
        assert_eq!((e[1].crc, e[1].name), (0x22, long.as_bytes()));
        assert_eq!((e[2].crc, e[2].name), (0xffff_ffff, &b"last"[..]));
    }
    // extra names are ignored; fewer names than crcs is refused; a name with no NUL is a missing name
    let f = ALL[0];
    assert_eq!(
        parse_extended(&ext_crcs(f, &[1]), &ext_names(&["a", "b"]), Endian::Little)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        parse_extended(&ext_crcs(f, &[1, 2]), &ext_names(&["a"]), Endian::Little).unwrap_err(),
        Error::Invalid("more extended version crcs than names")
    );
    assert!(parse_extended(&ext_crcs(f, &[1]), b"unterminated", Endian::Little).is_err());
    // a crc section whose size is not a multiple of 4 uses the whole words
    let mut c = ext_crcs(f, &[7]);
    c.push(0);
    assert_eq!(
        parse_extended(&c, &ext_names(&["a"]), Endian::Little)
            .unwrap()
            .len(),
        1
    );
    assert!(parse_extended(&[], &[], Endian::Little).unwrap().is_empty());
}

#[test]
fn versions_hostile() {
    for n in 0..200 {
        let b = vec![0xa5; n];
        let _ = Versions::parse(&b, Class::Elf32, Endian::Big).unwrap();
        let _ = parse_extended(&b, &b, Endian::Little);
    }
    let big = vec![0u8; ENTRY_SIZE * ((1 << 20) + 1)];
    assert_eq!(
        Versions::parse(&big, Class::Elf64, Endian::Little).unwrap_err(),
        Error::TooLarge("__versions entries")
    );
    let bigc = vec![0u8; 4 * ((1 << 20) + 1)];
    assert_eq!(
        parse_extended(&bigc, &[], Endian::Little).unwrap_err(),
        Error::TooLarge("extended version entries")
    );
}
