//! Rows `elf.header`, `elf.sections`, `elf.hostile`.
#![allow(
    unknown_lints,
    clippy::assert_is_empty,
    clippy::cast_possible_truncation,
    clippy::doc_markdown
)]
mod common;
use common::*;
use kmodkit::{Class, Elf, Endian, Error};

#[test]
fn elf_header() {
    for f in ALL {
        let file = build_elf(f, 1, &[sec(".modinfo", vec![1, 2, 3])]);
        let e = Elf::parse(&file).unwrap();
        assert_eq!(e.class, if f.elf32 { Class::Elf32 } else { Class::Elf64 });
        assert_eq!(e.endian, if f.big { Endian::Big } else { Endian::Little });
        assert_eq!(e.file_type, 1);
        assert_eq!(e.machine, if f.elf32 { 3 } else { 62 });
    }
    assert_eq!(
        Elf::parse(b"\x7fELG\x02\x01\x01\0\0\0\0\0\0\0\0\0").unwrap_err(),
        Error::BadMagic("ELF")
    );
    let mut bad = build_elf(ALL[0], 1, &[]);
    bad[4] = 3;
    assert_eq!(Elf::parse(&bad).unwrap_err(), Error::BadMagic("ELF class"));
    bad[4] = 2;
    bad[5] = 0;
    assert_eq!(
        Elf::parse(&bad).unwrap_err(),
        Error::BadMagic("ELF data encoding")
    );
}

#[test]
fn elf_sections() {
    for f in ALL {
        let mut nobits = sec("__bss_like", vec![9; 40]);
        nobits.kind = 8;
        let file = build_elf(
            f,
            1,
            &[
                sec(".modinfo", b"a=b\0".to_vec()),
                nobits,
                sec("__versions", vec![7; 5]),
            ],
        );
        let e = Elf::parse(&file).unwrap();
        assert_eq!(e.sections().len(), 5);
        let h = e.sections_named(b".modinfo").next().unwrap();
        assert_eq!(e.section_bytes(h).unwrap(), b"a=b\0");
        let h = e.sections_named(b"__versions").next().unwrap();
        assert_eq!(e.section_bytes(h).unwrap(), &[7; 5]);
        let h = e.sections_named(b"__bss_like").next().unwrap();
        assert_eq!(e.section_bytes(h).unwrap(), b"");
        assert_eq!(e.sections_named(b".shstrtab").count(), 1);
        assert_eq!(e.sections_named(b"nope").count(), 0);
        assert_eq!(e.section_name(&e.sections()[0]).unwrap(), b"");
    }
}

#[test]
fn elf_hostile() {
    let file = build_elf(ALL[0], 1, &[sec(".modinfo", b"a=b\0".to_vec())]);
    // every truncation and every single-byte change returns a value, never a panic
    for n in 0..file.len() {
        let _ = Elf::parse(&file[..n]).map(|e| {
            for h in e.sections() {
                let _ = e.section_name(h);
                let _ = e.section_bytes(h);
            }
        });
    }
    for i in 0..file.len() {
        for x in [0x00, 0xff, 0x80] {
            let mut m = file.clone();
            m[i] = x;
            let _ = Elf::parse(&m).map(|e| {
                for h in e.sections() {
                    let _ = e.section_name(h);
                    let _ = e.section_bytes(h);
                }
            });
        }
    }
    // a section count past the cap, from the escape in header 0
    let mut big = file.clone();
    let shoff = u64::from_le_bytes(big[40..48].try_into().unwrap()) as usize;
    big[60..62].copy_from_slice(&0u16.to_le_bytes()); // e_shnum 0: count is sh_size of header 0
    big[shoff + 32..shoff + 40].copy_from_slice(&u64::MAX.to_le_bytes());
    assert_eq!(
        Elf::parse(&big).unwrap_err(),
        Error::TooLarge("section count")
    );
    // a section whose range is outside the file reads as an error only when asked
    let mut off = file.clone();
    let h1 = shoff + 64;
    off[h1 + 24..h1 + 32].copy_from_slice(&u64::MAX.to_le_bytes());
    let e = Elf::parse(&off).unwrap();
    assert!(e.section_bytes(&e.sections()[1]).is_err());
    // e_shstrndx outside the table
    let mut idx = file.clone();
    idx[62..64].copy_from_slice(&200u16.to_le_bytes());
    assert!(Elf::parse(&idx).is_err());
    // a section header size smaller than a header
    let mut small = file;
    small[58..60].copy_from_slice(&8u16.to_le_bytes());
    assert!(Elf::parse(&small).is_err());
}

/// An ELF64 file of `count` sections, section 1 being the name table `table`, section `i >= 2` named `names(i)`.
fn named_sections(table: &[u8], count: u16, names: impl Fn(u16) -> u32) -> Vec<u8> {
    let shoff = 64 + table.len();
    let mut file = vec![0; shoff + usize::from(count) * 64];
    file[..6].copy_from_slice(b"\x7fELF\x02\x01");
    file[40..48].copy_from_slice(&(shoff as u64).to_le_bytes());
    file[58..60].copy_from_slice(&64u16.to_le_bytes());
    file[60..62].copy_from_slice(&count.to_le_bytes());
    file[62..64].copy_from_slice(&1u16.to_le_bytes());
    file[64..shoff].copy_from_slice(table);
    for i in 1..count {
        let h = shoff + 64 * usize::from(i);
        file[h..h + 4].copy_from_slice(&names(i).to_le_bytes());
    }
    let h = shoff + 64;
    file[h + 24..h + 32].copy_from_slice(&64u64.to_le_bytes());
    file[h + 32..h + 40].copy_from_slice(&(table.len() as u64).to_le_bytes());
    file
}

#[test]
fn elf_section_name_shared_and_out_of_range() {
    let table = b"\0abc\0de";
    // section 1 is unnamed here (name 0); the rest start at, inside, between and after the strings
    let starts = [1, 2, 4, 5, 6, 7, 8, 1];
    let file = named_sections(table, 10, |i| {
        if i < 2 { 0 } else { starts[usize::from(i) - 2] }
    });
    let e = Elf::parse(&file).unwrap();
    let want: [Option<&[u8]>; 8] = [
        Some(b"abc"),
        Some(b"bc"),
        Some(b""),
        Some(b"de"),
        Some(b"e"),
        Some(b""),
        None,
        Some(b"abc"),
    ];
    for (h, want) in e.sections().iter().skip(2).zip(want) {
        assert_eq!(e.section_name(h).ok(), want, "sh_name {}", h.name);
    }
    // a header the caller changed still reads its own name
    let mut h = *e.sections().get(2).unwrap();
    h.name = 3;
    assert_eq!(e.section_name(&h).unwrap(), b"c");
}

#[test]
fn elf_section_name_of_every_section_is_linear() {
    // 16000 sections all naming one 4 MiB string: a scan per call reads 64 GB
    let table = vec![b'a'; 4 << 20];
    let file = named_sections(&table, 16_000, |_| 1);
    let e = Elf::parse(&file).unwrap();
    let start = std::time::Instant::now();
    for h in e.sections().iter().skip(1) {
        assert_eq!(e.section_name(h).unwrap().len(), table.len() - 1);
        assert!(start.elapsed().as_secs() < 10, "a scan per section");
    }
}
