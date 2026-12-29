//! Rows `compress.sniff`, `compress.seam`.
#![allow(
    unknown_lints,
    clippy::assert_is_empty,
    clippy::cast_possible_truncation,
    clippy::doc_markdown
)]
mod common;
use common::*;
use kmodkit::compress::plain_module;
use kmodkit::{Compression, Decompressor, Error};
use std::borrow::Cow;

#[test]
fn compress_sniff() {
    assert_eq!(
        Compression::sniff(&[0x1F, 0x8B, 8, 0]),
        Some(Compression::Gzip)
    );
    assert_eq!(
        Compression::sniff(&[0xFD, b'7', b'z', b'X', b'Z', 0, 0]),
        Some(Compression::Xz)
    );
    assert_eq!(
        Compression::sniff(&[0x28, 0xB5, 0x2F, 0xFD, 0]),
        Some(Compression::Zstd)
    );
    // near misses and short inputs
    assert_eq!(Compression::sniff(&[0xFD, b'7', b'z', b'X', b'Z', 1]), None);
    assert_eq!(Compression::sniff(&[0x28, 0xB5, 0x2F]), None);
    assert_eq!(Compression::sniff(&[0x1F]), None);
    assert_eq!(Compression::sniff(&module_file(ALL[0])), None);
    assert_eq!(Compression::sniff(&[]), None);
    assert_eq!(
        Compression::from_suffix("a/b.ko.zst"),
        Some(Compression::Zstd)
    );
    assert_eq!(Compression::from_suffix("b.ko.xz"), Some(Compression::Xz));
    assert_eq!(Compression::from_suffix("b.ko.gz"), Some(Compression::Gzip));
    assert_eq!(Compression::from_suffix("b.ko"), None);
}

/// A decompressor that "decompresses" by returning fixed bytes, and records what it was asked.
struct Fixed(Vec<u8>, std::cell::Cell<Option<(Compression, usize)>>);
impl Decompressor for Fixed {
    fn decompress(
        &self,
        format: Compression,
        input: &[u8],
        max_output: usize,
    ) -> Result<Vec<u8>, Error> {
        self.1.set(Some((format, input.len())));
        let _ = max_output;
        Ok(self.0.clone())
    }
}

#[test]
fn compress_seam() {
    let elf = module_file(ALL[0]);
    let d = Fixed(elf.clone(), std::cell::Cell::new(None));
    // an uncompressed file is handed back borrowed, the decompressor is not called
    assert!(matches!(
        plain_module(&elf, &d, 1 << 20).unwrap(),
        Cow::Borrowed(_)
    ));
    assert_eq!(d.1.get(), None);
    // a compressed file goes through the caller's decompressor with the sniffed format
    let gz = [0x1F, 0x8B, 8, 0, 0, 0];
    let out = plain_module(&gz, &d, 1 << 20).unwrap();
    assert_eq!(&*out, &elf[..]);
    assert_eq!(d.1.get(), Some((Compression::Gzip, 6)));
    // a decompressor that ignores the cap is caught
    assert_eq!(
        plain_module(&gz, &d, 10).unwrap_err(),
        Error::TooLarge("decompressed module")
    );
}

#[test]
fn parse_names_the_compression_of_a_compressed_module() {
    for (head, format, name) in [
        (&[0x1F, 0x8B, 8, 0][..], Compression::Gzip, "gzip"),
        (&[0xFD, b'7', b'z', b'X', b'Z', 0], Compression::Xz, "xz"),
        (&[0x28, 0xB5, 0x2F, 0xFD], Compression::Zstd, "zstd"),
    ] {
        let err = kmodkit::Module::parse(head).unwrap_err();
        assert_eq!(err, kmodkit::Error::Compressed(format));
        assert_eq!(
            err.to_string(),
            format!("{name}-compressed module: decompress it first")
        );
    }
}
