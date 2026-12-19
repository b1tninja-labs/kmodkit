//! Row `real.compressed` (input R4): real modules compressed by the distribution's own gzip, xz and zstd, in the settings the
//! kernel's `Makefile.modinst` uses and in others, against what kmod 34.4 does with the same files
//! (`tools/real_compressed_truth.py`). Needs real files, so it is `#[ignore]`d:
//!
//! ```text
//! KMODKIT_REAL_KERNEL_DIR=<.../lib/modules/<release>/kernel> KMODKIT_REAL_TRUTH=<truth dir> \
//! KMODKIT_REAL_DECOMPRESS="python tools/real_compressed_decompress.py" \
//!     cargo test --release --test real_compressed -- --ignored --nocapture
//! ```
//!
//! `KMODKIT_REAL_DECOMPRESS` is a program and its arguments, split on white space. This test appends the format (`gzip`,
//! `xz`, `zstd`) and the output cap, writes the compressed bytes to its standard input and reads the module from its
//! standard output; status 3 means "above the cap", any other non-zero status "not a complete stream". The crate ships no
//! decompressor; this one is the test's.
#![allow(
    clippy::doc_markdown,
    clippy::too_many_lines,
    clippy::cast_possible_truncation
)]

use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};

use kmodkit::compress::plain_module;
use kmodkit::{Compression, Decompressor, Error, Module};

/// The test's decompressor: a child process.
struct Child {
    program: String,
    args: Vec<String>,
}

impl Decompressor for Child {
    fn decompress(
        &self,
        format: Compression,
        input: &[u8],
        max_output: usize,
    ) -> Result<Vec<u8>, Error> {
        let name = match format {
            Compression::Gzip => "gzip",
            Compression::Xz => "xz",
            Compression::Zstd => "zstd",
            _ => panic!("a format the test does not know"),
        };
        let mut child = Command::new(&self.program)
            .args(&self.args)
            .arg(name)
            .arg(max_output.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("start the decompressor named by KMODKIT_REAL_DECOMPRESS");
        let mut stdin = child.stdin.take().unwrap();
        let mut stdout = child.stdout.take().unwrap();
        let mut out = Vec::new();
        std::thread::scope(|s| {
            // feed on one thread and read on this one, so neither pipe fills up
            s.spawn(move || {
                let _ = stdin.write_all(input);
            });
            stdout.read_to_end(&mut out).unwrap();
        });
        let status = child.wait().unwrap();
        match status.code() {
            Some(0) => Ok(out),
            Some(3) => Err(Error::TooLarge("decompressed module")),
            _ => Err(Error::Decompress("decompressor refused the input")),
        }
    }
}

/// SHA-256, so a stale truth file or a module that changed on disk is noticed (FIPS 180-4).
fn sha256_hex(data: &[u8]) -> String {
    use std::fmt::Write as _;
    const K: [u32; 64] = [
        0x428a_2f98,
        0x7137_4491,
        0xb5c0_fbcf,
        0xe9b5_dba5,
        0x3956_c25b,
        0x59f1_11f1,
        0x923f_82a4,
        0xab1c_5ed5,
        0xd807_aa98,
        0x1283_5b01,
        0x2431_85be,
        0x550c_7dc3,
        0x72be_5d74,
        0x80de_b1fe,
        0x9bdc_06a7,
        0xc19b_f174,
        0xe49b_69c1,
        0xefbe_4786,
        0x0fc1_9dc6,
        0x240c_a1cc,
        0x2de9_2c6f,
        0x4a74_84aa,
        0x5cb0_a9dc,
        0x76f9_88da,
        0x983e_5152,
        0xa831_c66d,
        0xb003_27c8,
        0xbf59_7fc7,
        0xc6e0_0bf3,
        0xd5a7_9147,
        0x06ca_6351,
        0x1429_2967,
        0x27b7_0a85,
        0x2e1b_2138,
        0x4d2c_6dfc,
        0x5338_0d13,
        0x650a_7354,
        0x766a_0abb,
        0x81c2_c92e,
        0x9272_2c85,
        0xa2bf_e8a1,
        0xa81a_664b,
        0xc24b_8b70,
        0xc76c_51a3,
        0xd192_e819,
        0xd699_0624,
        0xf40e_3585,
        0x106a_a070,
        0x19a4_c116,
        0x1e37_6c08,
        0x2748_774c,
        0x34b0_bcb5,
        0x391c_0cb3,
        0x4ed8_aa4a,
        0x5b9c_ca4f,
        0x682e_6ff3,
        0x748f_82ee,
        0x78a5_636f,
        0x84c8_7814,
        0x8cc7_0208,
        0x90be_fffa,
        0xa450_6ceb,
        0xbef9_a3f7,
        0xc671_78f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for block in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (i, c) in block.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([c[0], c[1], c[2], c[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let mut v = h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7]
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(maj);
            v = [
                t1.wrapping_add(t2),
                v[0],
                v[1],
                v[2],
                v[3].wrapping_add(t1),
                v[4],
                v[5],
                v[6],
            ];
        }
        for i in 0..8 {
            h[i] = h[i].wrapping_add(v[i]);
        }
    }
    h.iter().fold(String::new(), |mut acc, x| {
        let _ = write!(acc, "{x:08x}");
        acc
    })
}

fn format_of(name: &str) -> Option<Compression> {
    match name {
        "gzip" => Some(Compression::Gzip),
        "xz" => Some(Compression::Xz),
        "zstd" => Some(Compression::Zstd),
        _ => None,
    }
}

/// One row of `variants.tsv`.
struct Row {
    variant: String,
    module: String,
    setting: String,
    magic: Option<Compression>,
    suffix: Option<Compression>,
    plain_sha256: String,
    plain_size: usize,
    kmod_ok: bool,
}

fn read_rows(truth: &std::path::Path) -> Vec<Row> {
    let text = fs::read_to_string(truth.join("variants.tsv")).unwrap();
    let mut lines = text.lines();
    let header: Vec<&str> = lines.next().unwrap().split('\t').collect();
    let col = |n: &str| header.iter().position(|h| *h == n).unwrap();
    let (c_var, c_mod, c_set, c_magic, c_suf, c_sha, c_psz, c_rc, c_eq) = (
        col("variant"),
        col("module"),
        col("setting"),
        col("magic"),
        col("suffix"),
        col("plain_sha256"),
        col("plain_size"),
        col("kmod_rc"),
        col("kmod_modinfo_equal"),
    );
    lines
        .map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            Row {
                variant: f[c_var].to_string(),
                module: f[c_mod].to_string(),
                setting: f[c_set].to_string(),
                magic: format_of(f[c_magic]),
                suffix: format_of(f[c_suf]),
                plain_sha256: f[c_sha].to_string(),
                plain_size: f[c_psz].parse().unwrap(),
                // kmod loaded the file and its modinfo equals the original's
                kmod_ok: f[c_rc] == "0" && f[c_eq] == "1",
            }
        })
        .collect()
}

/// What of a parsed module this test compares: everything the crate reads, in a form that does not borrow.
fn fingerprint(file: &[u8]) -> String {
    match Module::parse(file) {
        Err(e) => format!("err {e:?}"),
        Ok(m) => format!(
            "{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}",
            m.elf,
            m.modinfo,
            m.imports(),
            m.exports().ok(),
            m.this_module_name(),
            m.signature,
            m.warnings
        ),
    }
}

/// A deterministic generator for the mutation positions (no crate, no clock).
struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }
}

#[test]
#[ignore = "row real.compressed: needs KMODKIT_REAL_KERNEL_DIR, KMODKIT_REAL_TRUTH (tools/real_compressed_truth.py) and KMODKIT_REAL_DECOMPRESS"]
fn real_compressed() {
    let kernel = PathBuf::from(
        std::env::var("KMODKIT_REAL_KERNEL_DIR").expect("set KMODKIT_REAL_KERNEL_DIR"),
    );
    let truth = PathBuf::from(std::env::var("KMODKIT_REAL_TRUTH").expect("set KMODKIT_REAL_TRUTH"));
    let cmd = std::env::var("KMODKIT_REAL_DECOMPRESS").expect("set KMODKIT_REAL_DECOMPRESS");
    let mut parts = cmd.split_whitespace().map(str::to_string);
    let dec = Child {
        program: parts
            .next()
            .expect("KMODKIT_REAL_DECOMPRESS names a program"),
        args: parts.collect(),
    };
    let rows = read_rows(&truth);
    assert!(!rows.is_empty(), "no rows in variants.tsv");

    // fail fast and plainly when the named decompressor does not run at all (a wrong path costs minutes otherwise)
    let probe = rows
        .iter()
        .find(|r| r.kmod_ok && r.magic.is_some() && r.setting.ends_with("-kernel"))
        .expect("a kernel-setting row that kmod loads");
    let bytes = fs::read(truth.join(&probe.variant)).unwrap();
    let probed = plain_module(&bytes, &dec, usize::MAX >> 1);
    assert!(
        probed.is_ok(),
        "KMODKIT_REAL_DECOMPRESS does not run on {}: {probed:?}",
        probe.variant
    );

    let mut diffs: Vec<String> = Vec::new();
    let mut originals: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut per_setting: BTreeMap<String, [u32; 4]> = BTreeMap::new(); // rows, kmod ok, we ok, we agree with kmod
    let mut max_plain = (0usize, String::new());
    let mut max_comp = (0usize, String::new());
    let (mut n_sniff, mut n_suffix, mut n_identical, mut n_parsed) = (0, 0, 0, 0);
    let mut n_off_by_one = 0;
    let mut n_plain_borrowed = 0;
    let mut n_we_stricter = 0;
    let mut n_we_laxer = 0;
    let mut modules_ok = std::collections::BTreeSet::new();

    for r in &rows {
        let bytes = fs::read(truth.join(&r.variant)).unwrap();
        let file_name = r.variant.rsplit('/').next().unwrap();

        // 1. identification: by leading bytes and by suffix, against what the tool computed itself
        assert_eq!(
            Compression::sniff(&bytes),
            r.magic,
            "{}: sniff differs from the magic read by the tool",
            r.variant
        );
        n_sniff += 1;
        assert_eq!(
            Compression::from_suffix(file_name),
            r.suffix,
            "{}: from_suffix",
            r.variant
        );
        n_suffix += 1;

        if !originals.contains_key(&r.module) {
            let o = fs::read(kernel.join(&r.module)).unwrap();
            assert_eq!(
                sha256_hex(&o),
                r.plain_sha256,
                "{}: the module on disk is not the one the truth was made from",
                r.module
            );
            assert_eq!(o.len(), r.plain_size);
            originals.insert(r.module.clone(), o);
        }
        let orig = &originals[&r.module];
        assert_eq!(r.plain_sha256, sha256_hex(orig), "{}", r.variant);
        if r.plain_size > max_plain.0 {
            max_plain = (r.plain_size, r.module.clone());
        }
        let stat = per_setting.entry(r.setting.clone()).or_default();
        stat[0] += 1;
        stat[1] += u32::from(r.kmod_ok);

        // 2. not compressed (a plain module under a compressed name, or bytes no format claims): handed back borrowed
        if r.magic.is_none() {
            let out = plain_module(&bytes, &dec, 1 << 30).unwrap();
            assert!(
                matches!(out, std::borrow::Cow::Borrowed(_)),
                "{}",
                r.variant
            );
            n_plain_borrowed += 1;
            if r.kmod_ok {
                assert_eq!(&*out, &orig[..], "{}: plain bytes", r.variant);
                assert_eq!(fingerprint(&out), fingerprint(orig), "{}", r.variant);
                stat[2] += 1;
                stat[3] += 1;
            } else {
                // kmod refused it: so does the module reader, without a panic
                assert!(
                    Module::parse(&out).is_err(),
                    "{}: parsed what kmod refused",
                    r.variant
                );
                stat[3] += 1;
            }
            continue;
        }

        // 3. compressed: through the caller's decompressor, with a cap of exactly the module's size
        let ours = plain_module(&bytes, &dec, r.plain_size);
        match (&ours, r.kmod_ok) {
            (Ok(out), true) => {
                assert_eq!(
                    out.len(),
                    r.plain_size,
                    "{}: decompressed length",
                    r.variant
                );
                assert_eq!(&**out, &orig[..], "{}: decompressed bytes", r.variant);
                n_identical += 1;
                assert_eq!(
                    fingerprint(out),
                    fingerprint(orig),
                    "{}: parse of the decompressed module",
                    r.variant
                );
                n_parsed += 1;
                stat[2] += 1;
                stat[3] += 1;
                modules_ok.insert(r.module.clone());
                if bytes.len() > max_comp.0 {
                    max_comp = (bytes.len(), r.variant.clone());
                }
                // the cap is a bound, not a target: one byte less is refused, not truncated
                if r.setting.ends_with("-kernel") {
                    let short = plain_module(&bytes, &dec, r.plain_size - 1);
                    assert!(
                        matches!(short, Err(Error::TooLarge(_))),
                        "{}: cap of size-1 must give TooLarge, got {:?}",
                        r.variant,
                        short.as_ref().map(|c| c.len())
                    );
                    n_off_by_one += 1;
                }
            }
            (Ok(out), false) => {
                // kmod refused a file this test's decompressor took: not a crate property, recorded
                n_we_laxer += 1;
                stat[2] += 1;
                if out[..] == orig[..] {
                    diffs.push(format!(
                        "{} [{}]: kmod 34.4 refuses it, the test's decompressor reads it (same bytes as the module)",
                        r.variant, r.setting
                    ));
                } else {
                    diffs.push(format!(
                        "{} [{}]: kmod refuses it, the decompressor returned {} other bytes",
                        r.variant,
                        r.setting,
                        out.len()
                    ));
                }
                let _ = fingerprint(out); // must not panic
            }
            (Err(e), true) => {
                n_we_stricter += 1;
                diffs.push(format!(
                    "{} [{}]: kmod loads it, the test's decompressor refuses it ({e})",
                    r.variant, r.setting
                ));
            }
            (Err(_), false) => {
                stat[3] += 1;
            }
        }
    }

    // 4. bytes cut and altered at many places, per format: an error or a module, never a panic
    let mut lcg = Lcg(0x6b6d_6f64_6b69_7421);
    let mut mutants = 0;
    let mut mutants_ok = 0;
    for fmt in ["gzip", "xz", "zstd"] {
        // the smallest modules of the sample, kernel setting
        let mut picks: Vec<&Row> = rows
            .iter()
            .filter(|r| r.setting == format!("{fmt}-kernel"))
            .collect();
        picks.sort_by_key(|r| r.plain_size);
        for r in picks.iter().take(3) {
            let good = fs::read(truth.join(&r.variant)).unwrap();
            let mut cases: Vec<Vec<u8>> = Vec::new();
            for _ in 0..24 {
                cases.push(good[..(lcg.next() as usize) % good.len()].to_vec());
            }
            for _ in 0..24 {
                let mut m = good.clone();
                let at = (lcg.next() as usize) % m.len();
                m[at] ^= 1 << (lcg.next() % 8);
                cases.push(m);
            }
            for n in 0..=6.min(good.len()) {
                cases.push(good[..n].to_vec());
            }
            let mut junk = good.clone();
            junk.extend_from_slice(&[0xAA; 17]);
            cases.push(junk);
            for c in &cases {
                mutants += 1;
                if let Ok(out) = plain_module(c, &dec, 1 << 26) {
                    mutants_ok += 1;
                    let _ = fingerprint(&out);
                }
            }
        }
    }
    // content, not the name, decides: rows whose name and bytes name different formats were read like the others above
    let wrong: Vec<&Row> = rows.iter().filter(|r| r.magic != r.suffix).collect();

    println!("rows: {}", rows.len());
    println!("modules read from the kernel: {}", originals.len());
    println!("sniff / from_suffix checked: {n_sniff} / {n_suffix}");
    println!("decompressed bytes identical to the original, kmod loaded the file: {n_identical}");
    println!("  of which Module::parse equal to the original's: {n_parsed}");
    println!("  of which cap of size-1 refused with TooLarge: {n_off_by_one}");
    println!("not compressed, handed back borrowed: {n_plain_borrowed}");
    println!("wrong-suffix rows: {}", wrong.len());
    println!(
        "kmod refuses, this decompressor reads: {n_we_laxer}; kmod loads, this decompressor refuses: {n_we_stricter}"
    );
    println!(
        "mutations (cut, bit flip, garbage): {mutants}, of which still decompressed: {mutants_ok}"
    );
    println!(
        "largest plain module: {} bytes ({}); largest compressed file read: {} bytes ({})",
        max_plain.0, max_plain.1, max_comp.0, max_comp.1
    );
    println!("distinct modules decompressed: {}", modules_ok.len());
    for (s, v) in &per_setting {
        println!(
            "  {s:<34} rows {:>5}  kmod loads {:>5}  decompressed {:>5}  agree with kmod {:>5}",
            v[0], v[1], v[2], v[3]
        );
    }
    for d in &diffs {
        println!("DIFF {d}");
    }
    // The valid settings must all read back; the differences listed are kmod-versus-decompressor facts of the corrupted rows
    // and of the shapes kmod refuses, never a failure of the crate's own plumbing.
    let bad: Vec<&String> = diffs
        .iter()
        .filter(|d| d.contains("kmod loads it") && !d.contains("[corrupt-"))
        .collect();
    assert!(
        bad.is_empty(),
        "kmod loads a valid variant the decompressor refused: {bad:?}"
    );
}
