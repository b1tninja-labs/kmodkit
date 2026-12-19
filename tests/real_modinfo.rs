//! Rows `real.modinfo` and `real.versions` (explain part): every module of a real kernel against ground truth that
//! kmod and binutils wrote (`tools/real_truth_modinfo.py`). Needs real files, so it is `#[ignore]`d:
//!
//! ```text
//! KMODKIT_REAL_KERNEL_DIR=<.../lib/modules/<release>/kernel> KMODKIT_REAL_TRUTH=<truth dir> \
//!     cargo test --test real_modinfo -- --ignored --nocapture
//! ```
#![allow(clippy::doc_markdown, clippy::too_many_lines)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use kmodkit::crc::{Verdict, explain, same_magic};
use kmodkit::{Module, Symvers};

#[derive(Default)]
struct Truth {
    flags: BTreeMap<String, String>,
    raw_modinfo: Vec<u8>,
    kmod_modinfo: Vec<(String, String)>,
    imports: Vec<(String, u32)>,
    kmod_export_names: Vec<String>,
}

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

fn read_truth(path: &Path) -> Truth {
    let text = fs::read_to_string(path).unwrap();
    let mut t = Truth::default();
    for line in text.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        match f.first().copied().unwrap_or("") {
            "F" => {
                t.flags.insert(f[1].to_string(), unquote(f[2]));
            }
            "R" => t.raw_modinfo = unhex(f[1]),
            "M" => t.kmod_modinfo.push((unquote(f[1]), unquote(f[2]))),
            "I" => t
                .imports
                .push((unquote(f[1]), u32::from_str_radix(f[2], 16).unwrap())),
            "K" => t.kmod_export_names.push(unquote(f[1])),
            _ => {}
        }
    }
    t
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().is_some_and(|x| x == "ko") {
            out.push(p);
        }
    }
}

/// What kmod's `modinfo -0` prints for the `parm` tag: `name:description (type)` from `parm` and `parmtype`, and
/// `name:type` for a `parmtype` that has no `parm` (a parameter without a description).
fn kmod_parms(entries: &[(String, String)]) -> BTreeSet<String> {
    let types: BTreeMap<&str, &str> = entries
        .iter()
        .filter(|(k, _)| k == "parmtype")
        .filter_map(|(_, v)| v.split_once(':'))
        .collect();
    let mut described = BTreeSet::new();
    let mut out: BTreeSet<String> = entries
        .iter()
        .filter(|(k, _)| k == "parm")
        .map(|(_, v)| {
            let name = v.split(':').next().unwrap();
            described.insert(name);
            types
                .get(name)
                .map_or_else(|| v.clone(), |t| format!("{v} ({t})"))
        })
        .collect();
    for (name, ty) in &types {
        if !described.contains(name) {
            out.insert(format!("{name}:{ty}"));
        }
    }
    out
}

#[test]
#[ignore = "rows real.modinfo, real.versions: needs KMODKIT_REAL_KERNEL_DIR and KMODKIT_REAL_TRUTH (tools/real_truth_modinfo.py)"]
fn real_modinfo() {
    let dir = PathBuf::from(
        std::env::var("KMODKIT_REAL_KERNEL_DIR").expect("set KMODKIT_REAL_KERNEL_DIR"),
    );
    let truth_dir =
        PathBuf::from(std::env::var("KMODKIT_REAL_TRUTH").expect("set KMODKIT_REAL_TRUTH"));
    let mut files = Vec::new();
    walk(&dir, &mut files);
    files.sort();
    assert!(!files.is_empty(), "no .ko under {}", dir.display());

    let mut diffs: Vec<String> = Vec::new();
    let mut note = |m: String| diffs.push(m);
    let (mut n_entries, mut n_alias, mut n_imports, mut n_parm) = (0, 0, 0, 0);
    let mut vermagics = BTreeSet::new();
    let mut modules: Vec<(String, Vec<u8>, Truth)> = Vec::new();

    for f in &files {
        let rel = f
            .strip_prefix(&dir)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let t = read_truth(&truth_dir.join(format!("{}.truth", rel.replace('/', "__"))));
        let bytes = fs::read(f).unwrap();
        let m = match Module::parse(&bytes) {
            Ok(m) => m,
            Err(e) => {
                note(format!("{rel}: parse failed: {e:?}"));
                continue;
            }
        };
        if !m.warnings.is_empty() {
            note(format!("{rel}: warnings {:?}", m.warnings));
        }
        if m.signature.is_some() {
            note(format!("{rel}: unexpected signature"));
        }
        // the .modinfo section byte for byte: the kernel's `key=value` strings, split at NULs
        let Some(mi) = &m.modinfo else {
            note(format!("{rel}: no .modinfo"));
            continue;
        };
        let raw: Vec<&[u8]> = t
            .raw_modinfo
            .split(|&b| b == 0)
            .filter(|s| !s.is_empty())
            .collect();
        let ours: Vec<Vec<u8>> = mi
            .entries()
            .iter()
            .map(|e| [e.key, b"=", e.value].concat())
            .collect();
        if ours.len() != raw.len() || ours.iter().zip(&raw).any(|(a, b)| a.as_slice() != *b) {
            note(format!(
                "{rel}: .modinfo entries differ from readelf ({} vs {})",
                ours.len(),
                raw.len()
            ));
        }
        n_entries += ours.len();
        // kmod's view: every tag but parm/parmtype in file order; parm as the sorted set of `name:desc (type)`
        let key_str = |e: &kmodkit::modinfo::Entry<'_>| {
            (
                String::from_utf8_lossy(e.key).into_owned(),
                String::from_utf8_lossy(e.value).into_owned(),
            )
        };
        let all: Vec<(String, String)> = mi.entries().iter().map(key_str).collect();
        let plain = |v: &[(String, String)]| -> Vec<(String, String)> {
            v.iter()
                .filter(|(k, _)| k != "parm" && k != "parmtype")
                .cloned()
                .collect()
        };
        if plain(&all) != plain(&t.kmod_modinfo) {
            note(format!(
                "{rel}: tags/order differ from kmod modinfo -0:\n  ours {:?}\n  kmod {:?}",
                plain(&all),
                plain(&t.kmod_modinfo)
            ));
        }
        let parms = kmod_parms(&all);
        n_parm += parms.len();
        let kparms: BTreeSet<String> = t
            .kmod_modinfo
            .iter()
            .filter(|(k, _)| k == "parm")
            .map(|(_, v)| v.clone())
            .collect();
        if parms != kparms {
            note(format!(
                "{rel}: parm differs: ours {parms:?} kmod {kparms:?}"
            ));
        }
        // typed accessors against kmod's values
        let kget = |k: &str| {
            t.kmod_modinfo
                .iter()
                .find(|(a, _)| a == k)
                .map(|(_, v)| v.as_str())
        };
        for (k, ours) in [
            ("vermagic", mi.vermagic()),
            ("srcversion", mi.srcversion()),
            ("name", mi.name()),
            ("license", mi.license()),
            ("retpoline", mi.retpoline()),
        ] {
            if ours != kget(k) {
                note(format!("{rel}: {k}: ours {ours:?} kmod {:?}", kget(k)));
            }
        }
        let kdeps: Option<Vec<&str>> =
            kget("depends").map(|s| s.split(',').filter(|p| !p.is_empty()).collect());
        if mi.depends() != kdeps {
            note(format!(
                "{rel}: depends: ours {:?} kmod {kdeps:?}",
                mi.depends()
            ));
        }
        let kalias: Vec<&str> = t
            .kmod_modinfo
            .iter()
            .filter(|(k, _)| k == "alias")
            .map(|(_, v)| v.as_str())
            .collect();
        if mi.aliases() != kalias {
            note(format!(
                "{rel}: aliases differ ({} vs kmod {})",
                mi.aliases().len(),
                kalias.len()
            ));
        }
        n_alias += kalias.len();
        if mi.intree() != kget("intree").is_some() {
            note(format!("{rel}: intree"));
        }
        if let Some(v) = mi.vermagic() {
            vermagics.insert(v.to_string());
        }
        // the extended pair does not exist before v6.14
        if m.ext_versions.is_some() || t.flags["has_version_ext"] != "0" {
            note(format!("{rel}: extended version tables present"));
        }
        // imports and their CRCs against kmod's --dump-modversions, in table order
        let imps = m.imports().unwrap_or_default();
        let ours: Vec<(String, Option<u32>)> = imps
            .iter()
            .map(|e| (String::from_utf8_lossy(e.name).into_owned(), e.crc()))
            .collect();
        let theirs: Vec<(String, Option<u32>)> = t
            .imports
            .iter()
            .map(|(n, c)| (n.clone(), Some(*c)))
            .collect();
        if ours != theirs {
            note(format!(
                "{rel}: imports differ ({} vs kmod {})",
                ours.len(),
                theirs.len()
            ));
        }
        if imps.iter().any(|e| e.unterminated) {
            note(format!("{rel}: unterminated import name"));
        }
        n_imports += ours.len();
        modules.push((rel, bytes, t));
    }
    let n_modules = modules.len();

    // ---- explain: a Module.symvers-style table from the exports of all modules (readelf, not kmodkit) ----
    let table_text = fs::read_to_string(truth_dir.join("_exports.tsv")).unwrap();
    let table = Symvers::parse(&table_text).unwrap();
    // kmod's own check, written out: an import is accepted when its CRC equals the exporter's, as `check_version` does.
    let mut by_name: BTreeMap<&str, Vec<u32>> = BTreeMap::new();
    for e in table.exports() {
        by_name.entry(e.name).or_default().push(e.crc);
    }
    let kernel_magic = modules[0]
        .2
        .kmod_modinfo
        .iter()
        .find(|(k, _)| k == "vermagic")
        .unwrap()
        .1
        .clone();
    let (mut from_modules, mut from_vmlinux, mut ambiguous, mut mutated, mut magic_ok) =
        (0, 0, 0, 0, 0);
    for (rel, bytes, t) in &modules {
        let m = Module::parse(bytes).unwrap();
        let imps = m.imports().unwrap_or_default();
        let ex = explain(&imps, &table);
        for (name, crc) in &t.imports {
            let Some(f) = ex.findings.iter().find(|f| f.name == name.as_bytes()) else {
                if !t
                    .imports
                    .iter()
                    .take_while(|(n, _)| n != name)
                    .any(|(n, _)| n == name)
                {
                    note(format!("{rel}: no finding for {name}"));
                }
                continue;
            };
            match (by_name.get(name.as_str()), f.verdict) {
                (None, Verdict::NotExported) => from_vmlinux += 1,
                (Some(c), Verdict::Match(e)) if c[0] == *crc && e.crc == *crc => from_modules += 1,
                (Some(c), v) => note(format!(
                    "{rel}: {name}: kmod crc {crc:08x}, table {c:08x?}, verdict {v:?}"
                )),
                (None, v) => note(format!("{rel}: {name}: not in table but verdict {v:?}")),
            }
            ambiguous += usize::from(f.ambiguous);
        }
        if ex.mismatches().count() != 0 {
            note(format!(
                "{rel}: {} unexpected mismatches against the real table",
                ex.mismatches().count()
            ));
        }
        if ex.shadowed != 0 {
            note(format!("{rel}: {} shadowed imports", ex.shadowed));
        }
        let vm = t
            .kmod_modinfo
            .iter()
            .find(|(k, _)| k == "vermagic")
            .unwrap()
            .1
            .as_str();
        if same_magic(vm, &kernel_magic, true) && same_magic(vm, &kernel_magic, false) {
            magic_ok += 1;
        } else {
            note(format!("{rel}: vermagic {vm:?} vs {kernel_magic:?}"));
        }
        // one altered CRC: the first import that a module exports; kmod's check says that import, and only it, disagrees
        let Some((name, crc)) = t
            .imports
            .iter()
            .find(|(n, _)| by_name.contains_key(n.as_str()))
        else {
            continue;
        };
        let wrong = crc ^ 1;
        let altered: String = table_text
            .lines()
            .map(|l| {
                let f: Vec<&str> = l.split('\t').collect();
                if f[1] == name {
                    format!(
                        "0x{:08x}\t{}",
                        u32::from_str_radix(&f[0][2..], 16).unwrap() ^ 1,
                        f[1..].join("\t")
                    )
                } else {
                    l.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        let bad = Symvers::parse(&altered).unwrap();
        let ex = explain(&imps, &bad);
        let got: Vec<_> = ex.mismatches().collect();
        // kmod's verdict for every import against the altered table
        let expect: Vec<&str> = t
            .imports
            .iter()
            .filter(|(n, c)| bad.lookup(n).next().is_some_and(|e| e.crc != *c))
            .map(|(n, _)| n.as_str())
            .collect();
        let names: Vec<String> = got
            .iter()
            .map(|f| String::from_utf8_lossy(f.name).into_owned())
            .collect();
        if names != expect || expect != [name.as_str()] {
            note(format!(
                "{rel}: altered {name}: explain says {names:?}, kmod check says {expect:?}"
            ));
        } else if !matches!(got[0].verdict, Verdict::Mismatch { module_crc, export } if module_crc == u64::from(*crc) && export.crc == wrong)
        {
            note(format!(
                "{rel}: altered {name}: wrong mismatch payload {:?}",
                got[0].verdict
            ));
        } else {
            mutated += 1;
        }
    }
    println!(
        "modules {n_modules}; modinfo entries {n_entries}, aliases {n_alias}, parm {n_parm}; vermagics {}; imports {n_imports} \
         (from modules {from_modules}, from vmlinux/no table entry {from_vmlinux}, ambiguous {ambiguous}); \
         altered-CRC modules {mutated}; vermagic same_magic {magic_ok}",
        vermagics.len()
    );
    for d in &diffs {
        println!("DIFF {d}");
    }
    assert_eq!(files.len(), n_modules, "every file parsed");
    assert!(diffs.is_empty(), "{} differences", diffs.len());
}
