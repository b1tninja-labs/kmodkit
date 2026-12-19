//! Row `exports.real` (arm64 and the v7.x flag table): the exports of objects made by a real toolchain, `clang` and
//! `ld.lld -r -T module.lds`, from the kernel's own `export-internal.h` and `module.lds.S` at v6.12 and v7.3, against the
//! decoding of `llvm-readelf`. The objects and the truth are made by `tools/real_arm64_build.py` into a directory outside
//! the repository; nothing is committed. `#[ignore]`d:
//!
//! ```text
//! KMODKIT_REAL_TRUTH=<OUT_DIR of tools/real_arm64_build.py> cargo test --test real_arm64 -- --ignored --nocapture
//! ```
#![allow(clippy::doc_markdown, clippy::too_many_lines)]

use std::path::PathBuf;

use kmodkit::Module;
use kmodkit::exports::{Layout, Value};

/// ordinal, table, name, namespace (`-` none), crc, gpl, section, offset
type Row = (usize, String, String, String, u32, bool, String, u64);

struct Object {
    id: String,
    path: String,
    machine: String,
    endian: String,
    layout: String,
    gpl_mode: String,
    types: Vec<(String, usize)>,
    rows: Vec<Row>,
}

fn load(dir: &std::path::Path) -> Vec<Object> {
    let text = std::fs::read_to_string(dir.join("truth.tsv")).unwrap();
    let mut out: Vec<Object> = Vec::new();
    for line in text.lines() {
        let c: Vec<&str> = line.split('\t').collect();
        match c.first().copied().unwrap_or("") {
            "M" => out.push(Object {
                id: c[1].into(),
                path: c[2].into(),
                machine: c[3].into(),
                endian: c[4].into(),
                layout: c[5].into(),
                gpl_mode: c[6].into(),
                types: Vec::new(),
                rows: Vec::new(),
            }),
            "R" => out
                .last_mut()
                .unwrap()
                .types
                .push((c[1].into(), c[2].parse().unwrap())),
            "E" => out.last_mut().unwrap().rows.push((
                c[1].parse().unwrap(),
                c[2].into(),
                c[3].into(),
                c[4].into(),
                u32::from_str_radix(c[5], 16).unwrap(),
                c[6] == "1",
                c[7].into(),
                u64::from_str_radix(c[8], 16).unwrap(),
            )),
            _ => panic!("truth line {line}"),
        }
    }
    out
}

#[test]
#[ignore = "needs KMODKIT_REAL_TRUTH (tools/real_arm64_build.py OUT_DIR)"]
fn exports_real_arm64() {
    let dir = PathBuf::from(std::env::var("KMODKIT_REAL_TRUTH").expect("KMODKIT_REAL_TRUTH"));
    let objects = load(&dir);
    assert!(
        objects.len() >= 18,
        "the build makes 18 objects, truth has {}",
        objects.len()
    );
    let mut problems = Vec::new();
    let mut checked = 0;
    for o in &objects {
        let file = std::fs::read(dir.join(&o.path)).unwrap();
        let m = Module::parse(&file).unwrap_or_else(|e| panic!("{}: parse: {e:?}", o.id));
        let ex = m
            .exports()
            .unwrap_or_else(|e| panic!("{}: exports: {e:?}", o.id));
        let want_layout = match o.layout.as_str() {
            "32x3" => Layout::Prel32Ns,
            "64x3" => Layout::AbsoluteNs,
            other => panic!("truth layout {other}"),
        };
        if ex.layout != Some(want_layout) {
            problems.push(format!(
                "{}: layout {:?} not {want_layout:?}",
                o.id, ex.layout
            ));
        }
        // v7.x: one table and a flag table; no `_gpl` table exists to be ignored
        if ex.ignored_gpl_tables {
            problems.push(format!("{}: ignored_gpl_tables set", o.id));
        }
        if ex.entries.len() != o.rows.len() {
            problems.push(format!(
                "{}: {} exports, truth {}",
                o.id,
                ex.entries.len(),
                o.rows.len()
            ));
            continue;
        }
        for (e, t) in ex.entries.iter().zip(&o.rows) {
            checked += 1;
            let name = String::from_utf8_lossy(e.name).into_owned();
            let ns = e
                .namespace
                .map_or("-".into(), |n| String::from_utf8_lossy(n).into_owned());
            let (sec, off) = match e.value {
                Value::Section { index, offset } => {
                    let h = &m.elf.sections()[index];
                    (
                        String::from_utf8_lossy(m.elf.section_name(h).unwrap()).into_owned(),
                        offset,
                    )
                }
                other => (format!("{other:?}"), 0),
            };
            let got: Row = (
                t.0,
                t.1.clone(),
                name,
                ns,
                e.crc.unwrap_or(0),
                e.gpl_only,
                sec,
                off,
            );
            if e.crc.is_none() || got != *t {
                problems.push(format!("{}: entry {}: got {got:?}, truth {t:?}", o.id, t.0));
            }
        }
    }
    println!("objects {} exports compared {checked}", objects.len());
    for o in &objects {
        println!(
            "  {:24} {:8} {:6} {:5} {:6} {:?}",
            o.id, o.machine, o.endian, o.layout, o.gpl_mode, o.types
        );
    }
    assert!(
        problems.is_empty(),
        "{} differences:\n{}",
        problems.len(),
        problems.join("\n")
    );
}
