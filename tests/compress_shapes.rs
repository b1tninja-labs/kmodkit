//! What the real-compressed run (`docs/real-compressed.md`, `tests/real_compressed.rs`) showed about the seam, pinned with
//! synthetic bytes so it needs no real file: the cap is exact, content and not the name picks the format, and the stream
//! shapes kmod 34.4 refuses by their first bytes (`xz --format=lzma`, a leading zstd skippable frame) are not claimed.
#![allow(clippy::doc_markdown)]

use kmodkit::compress::plain_module;
use kmodkit::{Compression, Decompressor, Error};
use std::borrow::Cow;
use std::cell::RefCell;

/// Returns `n` bytes and records the format and the cap it was given.
struct Produce {
    n: usize,
    seen: RefCell<Vec<(Compression, usize)>>,
}

impl Decompressor for Produce {
    fn decompress(
        &self,
        format: Compression,
        _input: &[u8],
        max_output: usize,
    ) -> Result<Vec<u8>, Error> {
        self.seen.borrow_mut().push((format, max_output));
        Ok(vec![0x7F; self.n])
    }
}

/// The first bytes a real `gzip -n`, `xz --check=crc32` and `zstd` write (observed on 6.6.87.2 modules, 2026-12).
const GZIP_N: [u8; 10] = [0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 0, 3];
const XZ_CRC32: [u8; 12] = [
    0xFD, 0x37, 0x7A, 0x58, 0x5A, 0x00, 0x00, 0x01, 0x69, 0x22, 0xDE, 0x36,
];
const ZSTD_FRAME: [u8; 6] = [0x28, 0xB5, 0x2F, 0xFD, 0x64, 0x40];

#[test]
fn cap_is_exact() {
    let at = Produce {
        n: 100,
        seen: RefCell::default(),
    };
    // output of exactly the cap is accepted, one byte more is refused: the cap is a bound, not a truncation
    assert_eq!(plain_module(&XZ_CRC32, &at, 100).unwrap().len(), 100);
    assert_eq!(
        plain_module(&XZ_CRC32, &at, 99).unwrap_err(),
        Error::TooLarge("decompressed module")
    );
    // the decompressor is told the same cap
    assert_eq!(
        *at.seen.borrow(),
        [(Compression::Xz, 100), (Compression::Xz, 99)]
    );
}

#[test]
fn content_decides_not_the_name() {
    let d = Produce {
        n: 1,
        seen: RefCell::default(),
    };
    // plain_module takes bytes only; a module installed under another format's suffix is read as what its bytes are
    for (bytes, want) in [
        (&GZIP_N[..], Compression::Gzip),
        (&XZ_CRC32[..], Compression::Xz),
        (&ZSTD_FRAME[..], Compression::Zstd),
    ] {
        assert_eq!(Compression::sniff(bytes), Some(want));
        d.seen.borrow_mut().clear();
        plain_module(bytes, &d, 8).unwrap();
        assert_eq!(*d.seen.borrow(), [(want, 8)]);
    }
    // and the suffix says what the name says, whatever the bytes are
    assert_eq!(Compression::from_suffix("a.ko.xz"), Some(Compression::Xz));
    assert_ne!(
        Compression::from_suffix("a.ko.xz"),
        Compression::sniff(&GZIP_N)
    );
}

#[test]
fn not_compressed_is_borrowed_whatever_the_name_or_cap() {
    let d = Produce {
        n: 1,
        seen: RefCell::default(),
    };
    let elf = [0x7F, b'E', b'L', b'F', 2, 1, 1, 0, 0, 0, 0, 0];
    match plain_module(&elf, &d, 0).unwrap() {
        Cow::Borrowed(b) => assert_eq!(b, &elf),
        Cow::Owned(_) => panic!("copied an uncompressed module"),
    }
    assert!(d.seen.borrow().is_empty());
}

#[test]
fn shapes_kmod_does_not_take_by_their_first_bytes_are_not_claimed() {
    // `xz --format=lzma` (lzma-alone: properties byte, dictionary size) and a zstd skippable frame in front of the frame:
    // libkmod-file.c matches neither, and kmod 34.4 then refuses the file as an ELF.
    assert_eq!(
        Compression::sniff(&[0x5D, 0x00, 0x00, 0x00, 0x01, 0xFF]),
        None
    );
    assert_eq!(
        Compression::sniff(&[0x50, 0x2A, 0x4D, 0x18, 8, 0, 0, 0, b'k']),
        None
    );
    // a skippable frame magic is 0x184D2A50 through 0x184D2A5F: none of them is the zstd frame magic
    for low in 0x50..=0x5F {
        assert_eq!(Compression::sniff(&[low, 0x2A, 0x4D, 0x18]), None);
    }
}

#[test]
fn a_magic_alone_reaches_the_decompressor_which_decides() {
    // six bytes of magic and nothing else: identified, handed over; refusing it is the decompressor's job
    struct Refuse;
    impl Decompressor for Refuse {
        fn decompress(&self, _: Compression, _: &[u8], _: usize) -> Result<Vec<u8>, Error> {
            Err(Error::Decompress("cut short"))
        }
    }
    for b in [&GZIP_N[..2], &XZ_CRC32[..6], &ZSTD_FRAME[..4]] {
        assert_eq!(
            plain_module(b, &Refuse, 1 << 20).unwrap_err(),
            Error::Decompress("cut short")
        );
    }
    // one byte short of a magic is not identified
    assert_eq!(Compression::sniff(&XZ_CRC32[..5]), None);
    assert_eq!(Compression::sniff(&ZSTD_FRAME[..3]), None);
    assert_eq!(Compression::sniff(&GZIP_N[..1]), None);
}
