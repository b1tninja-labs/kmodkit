//! Row `exports.real`, the `value` part: where each export's `value` field points, against `readelf` (binutils only).
//! The truth is `tools/real_truth_values.py`, written outside the repository. `#[ignore]`d:
//!
//! ```text
//! KMODKIT_REAL_KERNEL_DIR=<.../lib/modules/<release>/kernel> KMODKIT_REAL_TRUTH=<dir with values.tsv> \
//!     cargo test --test real_values -- --ignored --nocapture
//! ```
#![allow(clippy::doc_markdown, clippy::too_many_lines)]

use std::collections::BTreeMap;
use std::path::PathBuf;

use kmodkit::Module;
use kmodkit::exports::Value;

/// name, kind, section or symbol, hex value
type Row = (String, String, String, u64);

#[test]
#[ignore = "needs KMODKIT_REAL_KERNEL_DIR and KMODKIT_REAL_TRUTH (tools/real_truth_values.py)"]
fn export_values_real() {
    let kdir =
        PathBuf::from(std::env::var("KMODKIT_REAL_KERNEL_DIR").expect("KMODKIT_REAL_KERNEL_DIR"));
    let dir = PathBuf::from(std::env::var("KMODKIT_REAL_TRUTH").expect("KMODKIT_REAL_TRUTH"));
    let text = std::fs::read_to_string(dir.join("values.tsv")).unwrap();
    let mut truth: Vec<(String, Vec<Row>)> = Vec::new();
    for line in text.lines() {
        let c: Vec<&str> = line.split('\t').collect();
        match c.first().copied().unwrap_or("") {
            "M" => truth.push((c[1].into(), Vec::new())),
            "V" => truth.last_mut().unwrap().1.push((
                c[3].into(),
                c[4].into(),
                c[5].into(),
                u64::from_str_radix(c[6], 16).unwrap(),
            )),
            _ => panic!("truth line {line}"),
        }
    }
    let mut problems = Vec::new();
    let (mut modules, mut total) = (0, 0);
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    for (path, want) in &truth {
        let file = std::fs::read(kdir.join(path)).unwrap();
        let m = Module::parse(&file).unwrap();
        let ex = m.exports().unwrap();
        let got: Vec<Row> = ex
            .entries
            .iter()
            .map(|e| {
                let name = String::from_utf8_lossy(e.name).into_owned();
                match e.value {
                    Value::Section { index, offset } => {
                        let h = &m.elf.sections()[index];
                        let s = String::from_utf8_lossy(m.elf.section_name(h).unwrap());
                        (name, "S".into(), s.into_owned(), offset)
                    }
                    Value::Absolute(v) => (name, "A".into(), "-".into(), v),
                    Value::Undefined(n) => {
                        (name, "U".into(), String::from_utf8_lossy(n).into_owned(), 0)
                    }
                    _ => (name, "?".into(), String::new(), 0),
                }
            })
            .collect();
        if !want.is_empty() {
            modules += 1;
        }
        total += got.len();
        for r in &got {
            *kinds.entry(r.1.clone()).or_default() += 1;
        }
        // truth for kind U carries the addend, which `Value::Undefined` does not: compare the symbol only
        let norm = |r: &Row| {
            (
                r.0.clone(),
                r.1.clone(),
                r.2.clone(),
                if r.1 == "U" { 0 } else { r.3 },
            )
        };
        let (a, b): (Vec<_>, Vec<_>) = (
            got.iter().map(norm).collect(),
            want.iter().map(norm).collect(),
        );
        if a != b {
            let first = a.iter().zip(&b).find(|(x, y)| x != y);
            problems.push(format!(
                "{path}: {} ours, {} truth, first difference {first:?}",
                a.len(),
                b.len()
            ));
        }
    }
    println!(
        "modules with exports {modules}, exports {total}, kinds {kinds:?}, problems {}",
        problems.len()
    );
    for p in problems.iter().take(40) {
        println!("PROBLEM {p}");
    }
    assert!(problems.is_empty(), "{} problems", problems.len());
}
