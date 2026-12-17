//! Row `real.index` (input R5): the readers against the files a real `depmod` wrote, and the answers of kmod itself.
//!
//! Needs `KMODKIT_REAL_KERNEL_DIR` (a `/lib/modules/<release>` directory) and `KMODKIT_REAL_TRUTH` (the directory
//! `tools/real_truth_index.py` wrote). Both stay outside the repository. Run with
//! `cargo test --test real_index -- --ignored --nocapture`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use kmodkit::builtin::{BuiltinModinfo, module_name, parse_builtin};
use kmodkit::index::{parse_alias, parse_dep, parse_symbols};
use kmodkit::index_bin::{Index, normalize_alias};

const IGNORE: &str =
    "row real.index: [real input] needs KMODKIT_REAL_KERNEL_DIR and KMODKIT_REAL_TRUTH (R5)";

fn dir(var: &str) -> PathBuf {
    PathBuf::from(std::env::var(var).unwrap_or_else(|_| panic!("set {var}")))
}

fn kernel(name: &str) -> Vec<u8> {
    fs::read(dir("KMODKIT_REAL_KERNEL_DIR").join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn kernel_text(name: &str) -> String {
    String::from_utf8(kernel(name)).expect("utf-8")
}

fn truth(name: &str) -> Vec<Vec<String>> {
    let text = fs::read_to_string(dir("KMODKIT_REAL_TRUTH").join(name))
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    text.lines()
        .map(|l| l.split('\t').map(str::to_owned).collect())
        .collect()
}

/// Undoes the escaping of `tools/real_truth_index.py` (`\\`, `\n`, `\t`).
fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(o) => out.push(o),
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn report(what: &str, checked: usize, bad: &[String]) {
    eprintln!("{what}: {checked} checked, {} differ", bad.len());
    for b in bad.iter().take(25) {
        eprintln!("  {b}");
    }
    assert!(bad.is_empty(), "{what}: {} differences", bad.len());
}

fn names(values: &[kmodkit::index_bin::Value<'_>]) -> Vec<String> {
    values
        .iter()
        .map(|v| String::from_utf8_lossy(v.value).into_owned())
        .collect()
}

/// Looks every row of a truth file up as kmod does (normalise, then wildcard search) and compares the answer.
fn check_search(what: &str, file: &str, index: &str) {
    let data = kernel(index);
    let idx = Index::parse(&data).expect("index opens");
    let rows = truth(file);
    let start = Instant::now();
    let mut bad = Vec::new();
    let mut hits = 0usize;
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    for r in &rows {
        let (kind, query, status, want) = (&r[0], &r[1], &r[2], &r[3..]);
        *kinds.entry(kind.clone()).or_default() += 1;
        match (normalize_alias(query), status.as_str()) {
            (Err(_), "inval") => {}
            (Ok(key), "ok") => match idx.search(key.as_bytes()) {
                Ok(v) => {
                    let got = names(&v);
                    if got != want {
                        bad.push(format!("{kind} {query:?}: kmod {want:?}, kmodkit {got:?}"));
                    }
                    if v.windows(2).any(|w| w[0].priority > w[1].priority) {
                        bad.push(format!("{query:?}: priorities not ascending"));
                    }
                    hits += usize::from(!got.is_empty());
                }
                Err(e) => bad.push(format!("{kind} {query:?}: kmodkit error {e}")),
            },
            (got, s) => bad.push(format!(
                "{kind} {query:?}: kmod status {s}, kmodkit normalize {got:?}"
            )),
        }
    }
    eprintln!(
        "{what}: {} queries ({kinds:?}), {hits} with a result, {:?}",
        rows.len(),
        start.elapsed()
    );
    report(what, rows.len(), &bad);
}

#[test]
#[ignore = "row real.index: [real input] needs KMODKIT_REAL_KERNEL_DIR and KMODKIT_REAL_TRUTH (R5)"]
fn real_index_text() {
    let _ = IGNORE;
    let dep = kernel_text("modules.dep");
    let lines = dep.lines().filter(|l| !l.is_empty()).count();
    assert_eq!(parse_dep(&dep).expect("modules.dep").len(), lines);
    let alias = kernel_text("modules.alias");
    let lines = alias
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .count();
    assert_eq!(parse_alias(&alias).expect("modules.alias").len(), lines);
    let sym = kernel_text("modules.symbols");
    let lines = sym
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .count();
    assert_eq!(parse_symbols(&sym).expect("modules.symbols").len(), lines);
    let builtin = kernel_text("modules.builtin");
    let lines = builtin.lines().filter(|l| !l.is_empty()).count();
    assert_eq!(
        parse_builtin(&builtin).expect("modules.builtin").len(),
        lines
    );
    eprintln!(
        "text files parse: dep {}, alias {}, symbols {}, builtin {}",
        parse_dep(&dep).unwrap().len(),
        parse_alias(&alias).unwrap().len(),
        parse_symbols(&sym).unwrap().len(),
        parse_builtin(&builtin).unwrap().len()
    );
}

#[test]
#[ignore = "row real.index: [real input] needs KMODKIT_REAL_KERNEL_DIR and KMODKIT_REAL_TRUTH (R5)"]
fn real_index_dep_bin() {
    let text = kernel_text("modules.dep");
    let lines = parse_dep(&text).unwrap();
    let data = kernel("modules.dep.bin");
    let idx = Index::parse(&data).unwrap();
    // Values under one module name are the lines of the modules of that name, in file order.
    let mut by_name: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for (l, raw) in lines.iter().zip(text.lines().filter(|l| !l.is_empty())) {
        by_name.entry(module_name(l.path)).or_default().push(raw);
    }
    let start = Instant::now();
    let mut bad = Vec::new();
    for (name, want) in &by_name {
        match idx.get(name.as_bytes()) {
            Ok(v) => {
                let got: Vec<String> = names(&v);
                if got != *want {
                    bad.push(format!("{name}: bin {got:?}, text {want:?}"));
                }
            }
            Err(e) => bad.push(format!("{name}: {e}")),
        }
    }
    eprintln!(
        "modules.dep.bin: {} names for {} lines, {:?}",
        by_name.len(),
        lines.len(),
        start.elapsed()
    );
    report("dep.bin against modules.dep", by_name.len(), &bad);

    // kmod's own view: its list is the line reversed.
    let mut bad = Vec::new();
    let rows = truth("dep.tsv");
    for r in &rows {
        let name = &r[0];
        let got = idx.get(name.as_bytes()).unwrap();
        if r[1] == "none" {
            if !got.is_empty() {
                bad.push(format!("{name}: kmod none, kmodkit {}", got.len()));
            }
            continue;
        }
        let Some(first) = got.first() else {
            bad.push(format!("{name}: kmod has it, kmodkit none"));
            continue;
        };
        let line = std::str::from_utf8(first.value).unwrap();
        let parsed = parse_dep(line).unwrap().remove(0);
        let mut kmod: Vec<&str> = r[3..].iter().map(String::as_str).collect();
        kmod.reverse();
        if parsed.path != r[2] || parsed.deps != kmod {
            bad.push(format!(
                "{name}: kmod {:?} {kmod:?}, kmodkit {parsed:?}",
                r[2]
            ));
        }
    }
    report("dep.bin against kmod", rows.len(), &bad);
}

#[test]
#[ignore = "row real.index: [real input] needs KMODKIT_REAL_KERNEL_DIR and KMODKIT_REAL_TRUTH (R5)"]
fn real_index_symbols_bin() {
    let text = kernel_text("modules.symbols");
    let syms = parse_symbols(&text).unwrap();
    let data = kernel("modules.symbols.bin");
    let idx = Index::parse(&data).unwrap();
    let mut want: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for s in &syms {
        want.entry(format!("symbol:{}", s.pattern))
            .or_default()
            .push(s.module.to_owned());
    }
    let mut bad = Vec::new();
    for (key, w) in &want {
        let got = names(&idx.get(key.as_bytes()).unwrap());
        if got != *w {
            bad.push(format!("{key}: bin {got:?}, text {w:?}"));
        }
        let found = names(&idx.search(key.as_bytes()).unwrap());
        if !found.iter().any(|m| w.contains(m)) {
            bad.push(format!("{key}: search {found:?} lacks {w:?}"));
        }
    }
    report("symbols.bin get against modules.symbols", want.len(), &bad);
    check_search(
        "symbols.bin search against kmod",
        "symbols.tsv",
        "modules.symbols.bin",
    );
}

#[test]
#[ignore = "row real.index: [real input] needs KMODKIT_REAL_KERNEL_DIR and KMODKIT_REAL_TRUTH (R5)"]
fn real_index_alias_bin() {
    // Every stored alias must be found for some instance of itself: the truth file holds those instances.
    check_search(
        "alias.bin search against kmod",
        "alias.tsv",
        "modules.alias.bin",
    );
    // And every (pattern, module) pair of the text must be reachable through the exact lookup.
    let text = kernel_text("modules.alias");
    let data = kernel("modules.alias.bin");
    let idx = Index::parse(&data).unwrap();
    let mut bad = Vec::new();
    let aliases = parse_alias(&text).unwrap();
    for a in &aliases {
        let Ok(key) = normalize_alias(a.pattern) else {
            bad.push(format!("{}: normalize refused", a.pattern));
            continue;
        };
        if !names(&idx.get(key.as_bytes()).unwrap())
            .iter()
            .any(|m| m == a.module)
        {
            bad.push(format!(
                "{} {}: get does not return the module",
                a.pattern, a.module
            ));
        }
    }
    report("alias.bin get against modules.alias", aliases.len(), &bad);
}

#[test]
#[ignore = "row real.index: [real input] needs KMODKIT_REAL_KERNEL_DIR and KMODKIT_REAL_TRUTH (R5)"]
#[allow(clippy::too_many_lines)]
fn real_index_builtin() {
    let list = kernel_text("modules.builtin");
    let paths = parse_builtin(&list).unwrap();
    let data = kernel("modules.builtin.bin");
    let idx = Index::parse(&data).unwrap();
    let mut bad = Vec::new();
    let listed: BTreeSet<String> = paths.iter().map(|p| module_name(p)).collect();
    for n in &listed {
        let v = idx.get(n.as_bytes()).unwrap();
        if v.len() != 1 || !v[0].value.is_empty() || v[0].priority != 0 {
            bad.push(format!("{n}: {v:?}"));
        }
    }
    report(
        "builtin.bin get against modules.builtin",
        listed.len(),
        &bad,
    );
    let rows = truth("builtin.tsv");
    let mut bad = Vec::new();
    for r in &rows {
        let present = !idx.get(r[0].as_bytes()).unwrap().is_empty();
        if present != (r[1] == "1") {
            bad.push(format!("{}: kmod {}, kmodkit {present}", r[0], r[1]));
        }
    }
    report("builtin.bin against kmod", rows.len(), &bad);

    check_search(
        "builtin.alias.bin search against kmod",
        "builtin_alias.tsv",
        "modules.builtin.alias.bin",
    );

    // modules.builtin.modinfo: strings, the alias= entries behind the alias index, and kmod's modinfo.
    let raw = kernel("modules.builtin.modinfo");
    let info = BuiltinModinfo::parse(&raw).unwrap();
    let strings = raw.split(|&b| b == 0).filter(|s| !s.is_empty()).count();
    eprintln!(
        "modinfo: {strings} strings, {} entries, {} without module, {} without equals, {} modules",
        info.entries().len(),
        info.without_module,
        info.without_equals,
        info.modules().len()
    );
    assert_eq!(
        info.entries().len() + info.without_module + info.without_equals,
        strings
    );
    assert_eq!(
        (
            info.without_module,
            info.without_equals,
            info.unterminated_tail
        ),
        (0, 0, false)
    );
    let aidx_data = kernel("modules.builtin.alias.bin");
    let aidx = Index::parse(&aidx_data).unwrap();
    let mut bad = Vec::new();
    let mut n = 0;
    for e in info.entries().iter().filter(|e| e.entry.key == b"alias") {
        n += 1;
        let value = std::str::from_utf8(e.entry.value).unwrap();
        let key = normalize_alias(value).unwrap();
        let module = String::from_utf8_lossy(e.module).into_owned();
        if !names(&aidx.search(key.as_bytes()).unwrap()).contains(&module) {
            bad.push(format!("{module} alias {value:?} not found by search"));
        }
    }
    report("builtin.alias.bin against modinfo alias=", n, &bad);

    // kmod returns the first contiguous run of a module's strings; kmodkit returns all of them. Any difference must be
    // such a case, never a missing or reordered string.
    let rows = truth("builtin_info.tsv");
    let mut bad = Vec::new();
    let mut noncontiguous = 0;
    let mut compared = 0;
    for r in &rows {
        if r.len() == 2 && r[1] == "-" {
            continue;
        }
        compared += 1;
        let ours: Vec<String> = info
            .module(&r[0])
            .map(|m| {
                m.entries()
                    .iter()
                    .map(|e| {
                        format!(
                            "{}={}",
                            String::from_utf8_lossy(e.key),
                            String::from_utf8_lossy(e.value)
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let kmod: Vec<String> = r[1..].iter().map(|x| unescape(x)).collect();
        let kmod = &kmod[..];
        if ours != kmod {
            if ours.len() > kmod.len() && ours.starts_with(kmod) {
                noncontiguous += 1;
            } else {
                bad.push(format!("{}: kmod {kmod:?}, kmodkit {ours:?}", r[0]));
            }
        }
    }
    eprintln!(
        "modinfo against kmod: {compared} built-in modules compared, {noncontiguous} with non-contiguous strings"
    );
    report("builtin modinfo against kmod", compared, &bad);
}
