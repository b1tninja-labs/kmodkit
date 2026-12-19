//! Row `real.sig`: the trailer reader against real modules signed by the kernel's own `scripts/sign-file.c`
//! (`tools/real_sig_truth.py`), with the answers of kmod 34.4, OpenSSL and the kernel's `mod_check_sig`. Needs real
//! files, so it is `#[ignore]`d:
//!
//! ```text
//! KMODKIT_REAL_KERNEL_DIR=<.../lib/modules/<release>/kernel> KMODKIT_REAL_TRUTH=<directory the script wrote> \
//!     cargo test --release --test real_sig -- --ignored --nocapture
//! ```
#![allow(
    clippy::cast_possible_truncation,
    clippy::doc_markdown,
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::too_many_lines
)]

use std::fs;
use std::path::PathBuf;

use kmodkit::Module;
use kmodkit::sig::{self, ID_PKCS7, MARKER, Violation};

fn unquote(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            out.push(u8::from_str_radix(&s[i + 1..i + 3], 16).unwrap());
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len() / 2)
        .map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap())
        .collect()
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && hay.windows(needle.len()).any(|w| w == needle)
}

/// The length of the DER element at the start of `b` (tag, length, content), `None` if the header is not DER.
fn der_total(b: &[u8]) -> Option<usize> {
    let len = *b.get(1)?;
    if len < 0x80 {
        return Some(2 + usize::from(len));
    }
    let n = usize::from(len & 0x7f);
    if n == 0 || n > 4 {
        return None;
    }
    let mut v = 0usize;
    for k in 0..n {
        v = (v << 8) | usize::from(*b.get(2 + k)?);
    }
    Some(2 + n + v)
}

/// What the loader said, from the driver around the kernel's `mod_check_sig`.
#[derive(Debug, PartialEq, Eq)]
enum Kernel {
    Unsigned,
    Checked {
        ret: i64,
        clean: i64,
        sig_len: u64,
        signed_len: usize,
    },
}

fn kernel(s: &str) -> Kernel {
    if s == "unsigned" {
        return Kernel::Unsigned;
    }
    let v: Vec<i64> = s
        .split(' ')
        .map(|kv| kv.split_once('=').unwrap().1.parse().unwrap())
        .collect();
    Kernel::Checked {
        ret: v[0],
        clean: v[1],
        sig_len: u64::try_from(v[2]).unwrap(),
        signed_len: usize::try_from(v[3]).unwrap(),
    }
}

const EBADMSG: i64 = -74;
const ENOPKG: i64 = -65;

#[test]
#[ignore = "row real.sig: needs KMODKIT_REAL_KERNEL_DIR and KMODKIT_REAL_TRUTH (tools/real_sig_truth.py)"]
fn real_sig() {
    let kdir = PathBuf::from(
        std::env::var("KMODKIT_REAL_KERNEL_DIR").expect("set KMODKIT_REAL_KERNEL_DIR"),
    );
    let tdir = PathBuf::from(std::env::var("KMODKIT_REAL_TRUTH").expect("set KMODKIT_REAL_TRUTH"));
    let truth = fs::read_to_string(tdir.join("truth.tsv")).unwrap();
    let mut diffs: Vec<String> = Vec::new();
    let mut note = |m: String| diffs.push(m);
    let flat = |rel: &str| rel.replace('/', "__");

    let (mut n_signed, mut n_orig, mut n_corrupt) = (0usize, 0usize, 0usize);
    let (mut bytes_signed, mut largest) = (0usize, 0usize);
    let mut kmod_agreed = 0usize;
    let mut kmod_notes: Vec<String> = Vec::new();
    let mut orig_seen = std::collections::BTreeSet::new();

    for line in truth.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        match f.first().copied().unwrap_or("") {
            "S" => {
                n_signed += 1;
                let (variant, rel) = (f[1], f[2]);
                let digest = variant.rsplit('-').next().unwrap();
                let size: usize = f[3].parse().unwrap();
                let sig_len: usize = f[4].parse().unwrap();
                let file_len: usize = f[5].parse().unwrap();
                let tag = format!("{variant} {rel}");
                // the truth itself: OpenSSL verified the CMS over exactly the unsigned module, and not over one
                // byte more or less; the CMS has no certificates and no signed attributes; the digest is the asked one
                let (ok, neg_short, neg_long) = (f[6], f[7], f[8]);
                if ok != "0" || neg_short == "0" || neg_long == "0" {
                    note(format!(
                        "{tag}: openssl controls {ok} {neg_short} {neg_long}"
                    ));
                }
                if f[9] != "1" || f[10] != "0" || f[11] != "0" || f[12] != digest {
                    note(format!("{tag}: asn1parse {:?}", &f[9..13]));
                }
                let k = kernel(&unquote(f[14]));
                let want = Kernel::Checked {
                    ret: 0,
                    clean: 0,
                    sig_len: sig_len as u64,
                    signed_len: size,
                };
                if k != want {
                    note(format!("{tag}: kernel said {k:?}"));
                }

                let orig = fs::read(kdir.join(rel)).unwrap();
                let signed = fs::read(tdir.join("signed").join(variant).join(flat(rel))).unwrap();
                let p7s = fs::read(tdir.join("p7s").join(variant).join(flat(rel))).unwrap();
                assert_eq!(
                    (orig.len(), signed.len(), p7s.len()),
                    (size, file_len, sig_len)
                );
                bytes_signed += signed.len();
                largest = largest.max(signed.len());

                // the trailer
                let t = match sig::find(&signed) {
                    Ok(Some(t)) => t,
                    other => {
                        note(format!("{tag}: find gave {other:?}"));
                        continue;
                    }
                };
                if t.signed_len != size || t.signed_len != orig.len() {
                    note(format!("{tag}: signed_len {} != {size}", t.signed_len));
                }
                if signed[..t.signed_len] != orig[..] {
                    note(format!("{tag}: the signed bytes are not the module"));
                }
                if t.data != &p7s[..] || t.info.sig_len as usize != sig_len {
                    note(format!(
                        "{tag}: signature data differs from sign-file's .p7s"
                    ));
                }
                if t.info.id_type != ID_PKCS7
                    || (
                        t.info.algo,
                        t.info.hash,
                        t.info.signer_len,
                        t.info.key_id_len,
                        t.info.pad,
                    ) != (0, 0, 0, 0, [0; 3])
                {
                    note(format!("{tag}: info block {:?}", t.info));
                }
                if !t.info.violations().is_empty() {
                    note(format!("{tag}: violations {:?}", t.info.violations()));
                }
                if t.data.first() != Some(&0x30) || der_total(t.data) != Some(t.data.len()) {
                    note(format!("{tag}: the signature data is not one DER SEQUENCE"));
                }
                if t.signed_len + t.data.len() + 12 + MARKER.len() != signed.len() {
                    note(format!("{tag}: lengths do not add up"));
                }

                // kmod's reading of the same trailer
                let (sig_id, signer, sig_key, hash, kmod_sig) = (
                    unquote(f[15]),
                    unquote(f[16]),
                    unquote(f[17]),
                    unquote(f[18]),
                    f[19],
                );
                let key_hex: String = sig_key.chars().filter(|c| *c != ':').collect();
                if sig_id != "PKCS#7"
                    || signer != "kmodkit throwaway signer"
                    || hash != digest
                    || key_hex.trim_start_matches('0') != f[13].trim_start_matches('0')
                {
                    note(format!(
                        "{tag}: kmod said {sig_id:?} {signer:?} {sig_key:?} {hash:?}"
                    ));
                }
                if contains(t.data, &unhex(kmod_sig)) {
                    kmod_agreed += 1;
                } else {
                    note(format!(
                        "{tag}: kmod's signature value is not inside the data we found"
                    ));
                }

                // the whole module with the trailer present equals the unsigned one
                let a = Module::parse(&signed);
                let b = Module::parse(&orig);
                match (&a, &b) {
                    (Ok(a), Ok(b)) => {
                        let same = a.image == &orig[..]
                            && a.signature.is_some()
                            && b.signature.is_none()
                            && format!("{:?}", a.elf.sections())
                                == format!("{:?}", b.elf.sections())
                            && a.elf.class == b.elf.class
                            && a.elf.endian == b.elf.endian
                            && a.elf.machine == b.elf.machine
                            && format!("{:?}", a.modinfo.as_ref().map(kmodkit::ModInfo::entries))
                                == format!(
                                    "{:?}",
                                    b.modinfo.as_ref().map(kmodkit::ModInfo::entries)
                                )
                            && format!("{:?}", a.imports()) == format!("{:?}", b.imports())
                            && a.warnings == b.warnings;
                        if !same {
                            note(format!("{tag}: signed parse differs from unsigned parse"));
                        }
                    }
                    _ => note(format!("{tag}: parse {:?} / {:?}", a.err(), b.err())),
                }
                // the unsigned original has no trailer (once per module)
                if orig_seen.insert(rel.to_string()) {
                    n_orig += 1;
                    if sig::find(&orig) != Ok(None) {
                        note(format!("{rel}: find on the unsigned original"));
                    }
                }
            }
            "C" => {
                n_corrupt += 1;
                let (case, rel) = (f[1], f[2]);
                let tag = format!("{case} {rel}");
                let data =
                    fs::read(tdir.join("corrupt").join(format!("{case}__{}", flat(rel)))).unwrap();
                assert_eq!(data.len(), f[3].parse::<usize>().unwrap());
                let k = kernel(&unquote(f[4]));
                let kmod_id = unquote(f[5]);
                let found = sig::find(&data);
                let parsed = Module::parse(&data); // must not panic whatever it returns
                match (&k, &found) {
                    (Kernel::Unsigned, Ok(None)) => {
                        if parsed.as_ref().is_ok_and(|m| m.signature.is_some()) {
                            note(format!("{tag}: unsigned, but parse found a signature"));
                        }
                    }
                    (
                        Kernel::Checked {
                            ret,
                            clean,
                            sig_len,
                            signed_len,
                        },
                        Ok(Some(t)),
                    ) => {
                        let v = t.info.violations();
                        let ok = *clean == 0
                            && t.signed_len == *signed_len
                            && u64::from(t.info.sig_len) == *sig_len
                            && match *ret {
                                0 => v.is_empty(),
                                ENOPKG => v.first() == Some(&Violation::NotPkcs7(t.info.id_type)),
                                EBADMSG => v == [Violation::NonZeroParams],
                                _ => false,
                            };
                        if !ok {
                            note(format!("{tag}: kernel {k:?}, kmodkit {t:?} {v:?}"));
                        }
                        if let Ok(m) = &parsed {
                            if m.image.len() != t.signed_len {
                                note(format!("{tag}: image length"));
                            }
                        }
                    }
                    (
                        Kernel::Checked {
                            ret: EBADMSG,
                            clean,
                            ..
                        },
                        Err(_),
                    ) if *clean == EBADMSG => {
                        if parsed.is_ok() {
                            note(format!("{tag}: parse accepted a rejected length"));
                        }
                    }
                    _ => note(format!("{tag}: kernel {k:?}, kmodkit {found:?}")),
                }
                // kmod: where it reports a signature, our trailer is there too (kmod's length test is `<`, the
                // kernel's `>=`, so a signature the size of the whole room is the one place kmod goes further)
                if !kmod_id.is_empty() {
                    let ours = matches!(found, Ok(Some(_)));
                    if !ours && case != "siglen_eq_room" {
                        note(format!(
                            "{tag}: kmod reports {kmod_id:?}, kmodkit finds none"
                        ));
                    }
                    if let Ok(Some(t)) = &found {
                        let want = ["PGP", "X509", "PKCS#7"].get(usize::from(t.info.id_type));
                        if want != Some(&kmod_id.as_str()) {
                            note(format!(
                                "{tag}: kmod sig_id {kmod_id:?}, id_type {}",
                                t.info.id_type
                            ));
                        }
                    }
                    kmod_notes.push(format!("{case}: kmod {kmod_id}"));
                }
            }
            _ => {}
        }
    }

    // fuzz of the trailer on the smallest and a middle signed module: every prefix, and every value of every byte of
    // the information block and the marker; nothing may panic
    let mut fuzz = 0usize;
    for rel in ["lib/crc8.ko", "net/netfilter/nf_conntrack_amanda.ko"] {
        let signed = fs::read(tdir.join("signed/v6.12-rsa-sha256").join(flat(rel))).unwrap();
        let tail = signed.len() - 40..signed.len();
        for i in tail.clone() {
            for v in 0..=255u8 {
                let mut m = signed.clone();
                m[i] = v;
                let _ = sig::find(&m);
                if signed.len() < 10_000 {
                    let _ = Module::parse(&m);
                }
                fuzz += 1;
            }
        }
        for n in 0..signed.len() {
            let _ = sig::find(&signed[..n]);
            if signed.len() < 10_000 {
                let _ = Module::parse(&signed[..n]);
            }
            fuzz += 1;
        }
    }

    println!(
        "signed modules {n_signed} ({n_orig} distinct, {bytes_signed} bytes, largest {largest}), kmod agreed {kmod_agreed}, \
         corrupted {n_corrupt}, fuzz inputs {fuzz}"
    );
    kmod_notes.sort();
    kmod_notes.dedup();
    println!("kmod reported a signature for: {kmod_notes:?}");
    for d in diffs.iter().take(40) {
        println!("DIFF {d}");
    }
    assert!(n_signed > 0 && n_corrupt > 0);
    assert!(diffs.is_empty(), "{} differences", diffs.len());
}
