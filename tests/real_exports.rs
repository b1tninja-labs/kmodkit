//! Rows `exports.real` and `this-module.name` against real modules, and the synthetic check of the name accessor.
//!
//! The real tests are `#[ignore]`d: they need a kernel's modules and the truth `tools/real_truth_exports.py` wrote from kmod and
//! binutils, both outside the repository.
//!
//!     KMODKIT_REAL_KERNEL_DIR=/lib/modules/<release>/kernel KMODKIT_REAL_TRUTH=<dir with truth.tsv> \
//!         cargo test --test real_exports -- --ignored --nocapture
#![allow(
    clippy::cast_possible_truncation,
    clippy::doc_markdown,
    clippy::too_many_lines
)]
mod common;
use common::*;
use kmodkit::exports::Layout;
use kmodkit::{Error, Module};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::Instant;

/// `struct module` head: `state`, a two-word `list_head`, then the name.
fn this_module(f: Fmt, name: &[u8], len: usize) -> Vec<u8> {
    let mut v = vec![0u8; len];
    let at = 3 * f.word();
    v[at..at + name.len()].copy_from_slice(name);
    v
}

fn named(f: Fmt, section: Vec<u8>) -> Vec<u8> {
    build_elf(f, 1, &[sec(".gnu.linkonce.this_module", section)])
}

#[test]
fn this_module_name_synthetic() {
    for f in ALL {
        let file = named(f, this_module(f, b"my_mod", 1216));
        let m = Module::parse(&file).unwrap();
        assert_eq!(m.this_module_name().unwrap(), Some(&b"my_mod"[..]));
        // the longest name: the field is `64 - word` bytes (`MODULE_NAME_LEN`), its last one the NUL
        let long = vec![b'a'; 63 - f.word()];
        let file = named(f, this_module(f, &long, 128));
        assert_eq!(
            Module::parse(&file).unwrap().this_module_name().unwrap(),
            Some(&long[..])
        );
        // no NUL in the field
        let full = vec![b'a'; 64 - f.word()];
        let file = named(f, this_module(f, &full, 128));
        assert!(matches!(
            Module::parse(&file).unwrap().this_module_name(),
            Err(Error::Invalid(_))
        ));
        // a name written at the neighbouring offsets is not it
        let mut s = this_module(f, b"", 128);
        s[2 * f.word()] = b'x';
        let file = named(f, s);
        assert_eq!(
            Module::parse(&file).unwrap().this_module_name().unwrap(),
            Some(&b""[..])
        );
        // too short to hold the field
        let file = named(f, vec![0; 2 * f.word() + 63]);
        assert!(matches!(
            Module::parse(&file).unwrap().this_module_name(),
            Err(Error::Truncated(_))
        ));
        // no section
        let file = build_elf(f, 1, &[sec(".modinfo", modinfo(&[("name", "x")], 0))]);
        assert_eq!(
            Module::parse(&file).unwrap().this_module_name().unwrap(),
            None
        );
    }
}

struct Truth {
    path: String,
    stem: String,
    modinfo_name: String,
    this_name: String,
    field_name: String,
    /// name, crc, gpl, namespace
    exports: Vec<(String, Option<u32>, bool, Option<String>)>,
    kmod: BTreeSet<String>,
}

fn load_truth(dir: &str) -> Vec<Truth> {
    let text = std::fs::read_to_string(PathBuf::from(dir).join("truth.tsv")).unwrap();
    let mut out: Vec<Truth> = Vec::new();
    for line in text.lines() {
        let c: Vec<&str> = line.split('\t').collect();
        match c.first().copied().unwrap_or("") {
            "M" => out.push(Truth {
                path: c[1].into(),
                stem: c[2].into(),
                modinfo_name: c[3].into(),
                this_name: c[4].into(),
                field_name: c[5].into(),
                exports: Vec::new(),
                kmod: BTreeSet::new(),
            }),
            "E" => out.last_mut().unwrap().exports.push((
                c[1].into(),
                (c[2] != "-").then(|| u32::from_str_radix(c[2], 16).unwrap()),
                c[3] == "1",
                (c[4] != "-").then(|| c[4].into()),
            )),
            "K" => {
                out.last_mut().unwrap().kmod.insert(c[1].into());
            }
            _ => panic!("truth line {line}"),
        }
    }
    out
}

fn same_name(a: &str, b: &str) -> bool {
    a.replace('-', "_") == b.replace('-', "_")
}

#[test]
#[ignore = "needs KMODKIT_REAL_KERNEL_DIR and KMODKIT_REAL_TRUTH (tools/real_truth_exports.py)"]
fn exports_and_name_real() {
    let kdir =
        PathBuf::from(std::env::var("KMODKIT_REAL_KERNEL_DIR").expect("KMODKIT_REAL_KERNEL_DIR"));
    let truth = load_truth(&std::env::var("KMODKIT_REAL_TRUTH").expect("KMODKIT_REAL_TRUTH"));
    let mut problems: Vec<String> = Vec::new();
    let mut layouts: BTreeMap<String, usize> = BTreeMap::new();
    let (mut with_exports, mut total_exports, mut gpl, mut ns, mut bytes) = (0, 0, 0, 0, 0usize);
    let mut kmod_extra = 0;
    let mut read_time = std::time::Duration::ZERO;
    for t in &truth {
        let file = std::fs::read(kdir.join(&t.path)).unwrap();
        bytes += file.len();
        let start = Instant::now();
        let parsed = std::panic::catch_unwind(|| {
            let m = Module::parse(&file).map_err(|e| format!("parse: {e}"))?;
            let name = m
                .this_module_name()
                .map_err(|e| format!("this_module_name: {e}"))?
                .map(|n| String::from_utf8_lossy(n).into_owned());
            let ex = m.exports().map_err(|e| format!("exports: {e}"))?;
            let entries: Vec<_> = ex
                .entries
                .iter()
                .map(|e| {
                    (
                        String::from_utf8_lossy(e.name).into_owned(),
                        e.crc,
                        e.gpl_only,
                        e.namespace.map(|n| String::from_utf8_lossy(n).into_owned()),
                    )
                })
                .collect();
            Ok::<_, String>((name, ex.layout, entries))
        });
        read_time += start.elapsed();
        let (name, layout, mut entries) = match parsed {
            Err(_) => {
                problems.push(format!("{}: PANIC", t.path));
                continue;
            }
            Ok(Err(e)) => {
                problems.push(format!("{}: {e}", t.path));
                continue;
            }
            Ok(Ok(x)) => x,
        };
        *layouts.entry(format!("{layout:?}")).or_default() += 1;
        // this-module.name: the struct's name against modinfo(8), the .modinfo field, and the file name
        match name.as_deref() {
            Some(n) if n == t.this_name && n == t.modinfo_name && n == t.field_name => {}
            other => problems.push(format!(
                "{}: this_module {other:?}, readelf {:?}, modinfo {:?}, .modinfo {:?}",
                t.path, t.this_name, t.modinfo_name, t.field_name
            )),
        }
        if !same_name(name.as_deref().unwrap_or(""), &t.stem) {
            problems.push(format!(
                "{}: name {name:?} is not the file name {:?}",
                t.path, t.stem
            ));
        }
        // exports.real: name set, CRC, GPL and namespace per export
        let mut want = t.exports.clone();
        want.sort();
        entries.sort();
        if entries != want {
            let a: BTreeSet<_> = entries.iter().collect();
            let b: BTreeSet<_> = want.iter().collect();
            problems.push(format!(
                "{}: exports differ; only ours {:?}, only truth {:?}",
                t.path,
                a.difference(&b).take(3).collect::<Vec<_>>(),
                b.difference(&a).take(3).collect::<Vec<_>>()
            ));
        }
        // kmod's view: its strings are the names, plus the namespaces it cannot tell apart from names
        let mut kmod_want: BTreeSet<String> = entries.iter().map(|e| e.0.clone()).collect();
        kmod_want.extend(entries.iter().filter_map(|e| e.3.clone()));
        if kmod_want != t.kmod {
            problems.push(format!(
                "{}: kmod strings {:?} differ from names and namespaces {:?}",
                t.path,
                t.kmod.difference(&kmod_want).take(3).collect::<Vec<_>>(),
                kmod_want.difference(&t.kmod).take(3).collect::<Vec<_>>()
            ));
        }
        if !t.kmod.is_empty() && t.exports.is_empty() {
            kmod_extra += 1;
        }
        if !entries.is_empty() {
            with_exports += 1;
        }
        total_exports += entries.len();
        gpl += entries.iter().filter(|e| e.2).count();
        ns += entries.iter().filter(|e| e.3.is_some()).count();
    }
    println!(
        "modules {}, with exports {with_exports}, exports {total_exports} (gpl {gpl}, namespaced {ns}), {bytes} bytes read, \
         layouts {layouts:?}, kmod strings with no export {kmod_extra}, parse+exports+name time {read_time:?}, problems {}",
        truth.len(),
        problems.len()
    );
    for p in problems.iter().take(40) {
        println!("PROBLEM {p}");
    }
    assert!(problems.is_empty(), "{} problems", problems.len());
    // every layout seen on 6.6 is a place-relative one
    assert!(
        layouts
            .keys()
            .all(|k| k == "None" || k.starts_with("Some(Prel32")),
        "{layouts:?}"
    );
    let _ = Layout::Prel32Ns;
}
