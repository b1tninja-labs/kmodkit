//! Rows `sig.trailer`, `sig.check`, `sig.hostile`.
#![allow(
    unknown_lints,
    clippy::assert_is_empty,
    clippy::cast_possible_truncation,
    clippy::doc_markdown
)]
mod common;
use common::*;
use kmodkit::Error;
use kmodkit::sig::{self, ID_PKCS7, INFO_LEN, MARKER, Violation};

#[test]
fn sig_trailer() {
    assert_eq!(MARKER.len(), 28);
    assert_eq!(INFO_LEN, 12);
    let body = module_file(ALL[0]);
    let s = vec![0xAB; 300];
    for f in ALL {
        let signed = sign_pkcs7(module_file(f), &s);
        let t = sig::find(&signed).unwrap().unwrap();
        assert_eq!(t.signed_len, module_file(f).len());
        assert_eq!(t.data, &s[..]);
        assert_eq!(t.info.sig_len, 300);
        assert_eq!(t.info.id_type, ID_PKCS7);
        assert!(t.info.violations().is_empty());
    }
    // the length is big-endian whatever the ELF byte order: 0x0102 = 258 bytes
    let signed = sign_pkcs7(body.clone(), &vec![1u8; 0x0102]);
    assert_eq!(sig::find(&signed).unwrap().unwrap().info.sig_len, 0x0102);
    // unsigned files, and files too short to hold the marker
    assert_eq!(sig::find(&body).unwrap(), None);
    assert_eq!(sig::find(b"").unwrap(), None);
    assert_eq!(sig::find(&MARKER[1..]).unwrap(), None);
    // an empty signature is allowed when signed bytes exist
    let empty = sign_pkcs7(body.clone(), &[]);
    let t = sig::find(&empty).unwrap().unwrap();
    assert_eq!((t.data.len(), t.signed_len), (0, body.len()));
}

#[test]
fn sig_check() {
    let body = module_file(ALL[0]);
    let mk = |id: u8, params: [u8; 5], pad: [u8; 3]| {
        let file = sign(body.clone(), b"sig", id, params, pad, 3);
        let t = sig::find(&file).unwrap().unwrap();
        t.info.violations()
    };
    assert_eq!(mk(2, [0; 5], [0; 3]), []);
    assert_eq!(mk(0, [0; 5], [0; 3]), [Violation::NotPkcs7(0)]);
    assert_eq!(mk(1, [0; 5], [0; 3]), [Violation::NotPkcs7(1)]);
    for i in [0usize, 1, 3, 4] {
        let mut p = [0u8; 5];
        p[i] = 1;
        assert_eq!(mk(2, p, [0; 3]), [Violation::NonZeroParams], "param {i}");
    }
    for i in 0..3 {
        let mut pad = [0u8; 3];
        pad[i] = 9;
        assert_eq!(mk(2, [0; 5], pad), [Violation::NonZeroParams], "pad {i}");
    }
    assert_eq!(
        mk(7, [1; 5], [0; 3]),
        [Violation::NotPkcs7(7), Violation::NonZeroParams]
    );
}

#[test]
fn sig_hostile() {
    let body = module_file(ALL[0]);
    // marker alone is an unsigned file for the loader (`info->len > markerlen`); one byte more is a signed file with
    // no room for the information block
    assert_eq!(sig::find(MARKER).unwrap(), None);
    let mut one = vec![0u8];
    one.extend_from_slice(MARKER);
    assert_eq!(
        sig::find(&one).unwrap_err(),
        Error::Truncated("module signature information block")
    );
    let mut short = vec![0u8; INFO_LEN];
    short.extend_from_slice(MARKER);
    assert!(sig::find(&short).is_err());
    // sig_len at or beyond the room before the information block is refused (the kernel's `>=` rule)
    let n = body.len();
    let ok = sign(body.clone(), &[0; 5], 2, [0; 5], [0; 3], 5);
    assert!(sig::find(&ok).is_ok());
    let exact = sign(Vec::new(), &[0; 5], 2, [0; 5], [0; 3], 5);
    assert_eq!(
        sig::find(&exact).unwrap_err(),
        Error::Invalid("sig_len leaves no signed bytes")
    );
    for len in [u32::MAX, 0x8000_0000, (n + 5) as u32, (n + 6) as u32] {
        let bad = sign(body.clone(), &[0; 5], 2, [0; 5], [0; 3], len);
        assert!(sig::find(&bad).is_err(), "{len}");
    }
    // every truncation of a signed file returns a value
    let signed = sign_pkcs7(body, &[1; 40]);
    for n in 0..signed.len() {
        let _ = sig::find(&signed[..n]);
    }
}
