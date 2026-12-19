//! Regression tests for the cases the real run of row `real.sig` (`tests/real_sig.rs`) compared with the kernel's
//! `mod_check_sig` driver: the smallest files around the marker, where the loader's `info->len > markerlen` and
//! `modlen <= sizeof(ms)` tests decide. The expected answers were printed by the kernel's own function
//! (`docs/real-sig.md`), not derived from this crate.
#![allow(
    unknown_lints,
    clippy::assert_is_empty,
    clippy::cast_possible_truncation,
    clippy::doc_markdown
)]
mod common;
use common::MARKER;
use kmodkit::sig;
use kmodkit::{Error, Module};

fn info(sig_len: u32) -> Vec<u8> {
    let mut v = vec![0, 0, 2, 0, 0, 0, 0, 0];
    v.extend_from_slice(&sig_len.to_be_bytes());
    v
}

#[test]
fn marker_only_is_unsigned() {
    // the kernel: a file the size of the marker is not looked at for the marker ("unsigned module")
    assert_eq!(sig::find(MARKER).unwrap(), None);
    // so the ELF reader, not the trailer reader, is what refuses it
    assert!(matches!(
        Module::parse(MARKER),
        Err(Error::Truncated(_) | Error::BadMagic(_))
    ));
    assert!(!matches!(
        Module::parse(MARKER),
        Err(Error::Truncated("module signature information block"))
    ));
}

#[test]
fn smallest_signed_files() {
    let with_marker = |mut v: Vec<u8>| {
        v.extend_from_slice(MARKER);
        v
    };
    // the kernel's answer for each (EBADMSG: `modlen <= sizeof(ms)`, i.e. nothing before the information block)
    for n in 1..=12 {
        assert!(
            sig::find(&with_marker(vec![0; n])).is_err(),
            "{n} bytes before the marker"
        );
    }
    assert!(sig::find(&with_marker(info(0))).is_err()); // 12 bytes: only the block
    // one signed byte and a zero-length signature: accepted by `mod_check_sig`
    let mut one = vec![0x7f];
    one.extend(info(0));
    let one = with_marker(one);
    let t = sig::find(&one).unwrap().unwrap();
    assert_eq!((t.signed_len, t.data.len(), t.info.sig_len), (1, 0, 0));
    assert!(t.info.violations().is_empty());
    // a signature as long as everything before the block leaves no signed bytes: `sig_len >= modlen - 12`
    let mut b = vec![0x7f, 1, 2];
    b.extend(info(3));
    assert!(sig::find(&with_marker(b)).is_err());
}
