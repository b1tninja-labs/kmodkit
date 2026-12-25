//! ELF32 (both byte orders) and ELF64 big endian, and the `struct module` name offset on arm64: objects made by `clang` and
//! `ld.lld -r` from the forms `modpost` writes into a `.mod.c`, against the decoding of `llvm-readelf`
//! (`docs/real-elf32.md`). The objects and the truth are made by `tools/real_elf32_build.py` into a directory outside the
//! repository; nothing is committed. `#[ignore]`d:
//!
//! ```text
//! KMODKIT_REAL_TRUTH=<OUT_DIR of tools/real_elf32_build.py> cargo test --test real_elf32 -- --ignored --nocapture
//! ```
#![allow(clippy::doc_markdown, clippy::too_many_lines)]

use std::path::{Path, PathBuf};

use kmodkit::{Endian, Error, Module, elf::Class};

#[derive(Default)]
struct Object {
    id: String,
    path: String,
    class: String,
    endian: String,
    machine: String,
    name_offset: usize,
    name: String,
    modinfo: Vec<(String, String)>,
    versions: Vec<(u64, String)>,
    ext: Vec<(u32, String)>,
    exports: usize,
    signed_path: String,
    signed_len: usize,
    sig_len: usize,
}

fn load(dir: &Path) -> Vec<Object> {
    let text = std::fs::read_to_string(dir.join("truth.tsv")).unwrap();
    let mut out: Vec<Object> = Vec::new();
    for line in text.lines() {
        let c: Vec<&str> = line.split('\t').collect();
        if let ["M", id, path, class, endian, machine] = c.as_slice() {
            out.push(Object {
                id: (*id).into(),
                path: (*path).into(),
                class: (*class).into(),
                endian: (*endian).into(),
                machine: (*machine).into(),
                ..Object::default()
            });
            continue;
        }
        let o = out.last_mut().unwrap();
        match c.as_slice() {
            ["T", offset, _size, name] => {
                o.name_offset = offset.parse().unwrap();
                o.name = (*name).into();
            }
            ["I", key, value] => o.modinfo.push(((*key).into(), (*value).into())),
            ["V", crc, name] => o
                .versions
                .push((u64::from_str_radix(crc, 16).unwrap(), (*name).into())),
            ["X", crc, name] => o
                .ext
                .push((u32::from_str_radix(crc, 16).unwrap(), (*name).into())),
            ["E", count] => o.exports = count.parse().unwrap(),
            ["S", path, signed_len, sig_len] => {
                o.signed_path = (*path).into();
                o.signed_len = signed_len.parse().unwrap();
                o.sig_len = sig_len.parse().unwrap();
            }
            _ => panic!("truth line {line}"),
        }
    }
    out
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

/// Everything kmodkit reads of one opened module, compared with the truth.
fn check(m: &Module<'_>, o: &Object, what: &str, problems: &mut Vec<String>) {
    let mut bad = |msg: String| problems.push(format!("{} {what}: {msg}", o.id));
    let class = match m.elf.class {
        Class::Elf32 => "32",
        Class::Elf64 => "64",
    };
    let endian = match m.elf.endian {
        Endian::Little => "little",
        Endian::Big => "big",
    };
    if (class, endian) != (o.class.as_str(), o.endian.as_str()) {
        bad(format!("class {class} {endian}"));
    }
    if !m.warnings.is_empty() {
        bad(format!("warnings {:?}", m.warnings));
    }

    let modinfo: Vec<(String, String)> = m.modinfo.as_ref().map_or_else(Vec::new, |i| {
        i.entries()
            .iter()
            .map(|e| (text(e.key), text(e.value)))
            .collect()
    });
    if modinfo != o.modinfo {
        bad(format!("modinfo {modinfo:?}"));
    }

    let header = m
        .elf
        .sections_named(b".gnu.linkonce.this_module")
        .next()
        .unwrap();
    let section = m.elf.section_bytes(header).unwrap();
    match m.this_module_name() {
        Ok(Some(n)) => {
            let at = n.as_ptr() as usize - section.as_ptr() as usize;
            if text(n) != o.name || at != o.name_offset {
                bad(format!("name {} at {at}", text(n)));
            }
        }
        other => bad(format!("name {other:?}")),
    }

    // `__versions` is absent from the extended-only objects.
    let versions: Vec<(u64, String)> = m.versions.as_ref().map_or_else(Vec::new, |v| {
        if v.trailing != 0 || v.entries.iter().any(|e| e.unterminated) {
            bad(format!("versions trailing {}", v.trailing));
        }
        v.entries
            .iter()
            .map(|e| (e.crc_word, text(e.name)))
            .collect()
    });
    if versions != o.versions || m.versions.is_some() == o.versions.is_empty() {
        bad(format!("versions {versions:?}"));
    }
    let ext: Vec<(u32, String)> = m
        .ext_versions
        .iter()
        .flatten()
        .map(|e| (e.crc, text(e.name)))
        .collect();
    if ext != o.ext || m.ext_versions.is_some() == o.ext.is_empty() {
        bad(format!("extended {ext:?}"));
    }
    let imports: Vec<(u64, String)> = m
        .imports()
        .unwrap_or_default()
        .iter()
        .map(|e| (e.crc_word, text(e.name)))
        .collect();
    let want: Vec<(u64, String)> = if o.ext.is_empty() {
        o.versions.clone()
    } else {
        o.ext
            .iter()
            .map(|(c, n)| (u64::from(*c), n.clone()))
            .collect()
    };
    if imports != want {
        bad(format!("imports {imports:?}"));
    }

    // x86-64 and AArch64 are read; every other machine is refused when it exports something, and not otherwise.
    let supported =
        o.class == "64" && (o.machine.contains("X86_64") || o.machine.contains("AARCH64"));
    match m.exports() {
        Ok(ex) if o.exports == 0 => {
            if !ex.entries.is_empty() || ex.layout.is_some() {
                bad(format!("exports of nothing {ex:?}"));
            }
        }
        Ok(ex) if supported && ex.entries.len() == o.exports => {}
        Err(Error::Unsupported(_)) if !supported && o.exports > 0 => {}
        other => bad(format!("exports ({} expected) {other:?}", o.exports)),
    }
}

#[test]
#[ignore = "needs KMODKIT_REAL_TRUTH (tools/real_elf32_build.py OUT_DIR)"]
fn elf32_and_big_endian_real() {
    let dir = PathBuf::from(std::env::var("KMODKIT_REAL_TRUTH").expect("KMODKIT_REAL_TRUTH"));
    let objects = load(&dir);
    assert!(
        objects.len() >= 72,
        "the build makes 72 objects, truth has {}",
        objects.len()
    );
    let mut problems = Vec::new();
    let (mut modinfo, mut versions, mut ext) = (0, 0, 0);
    for o in &objects {
        let file = std::fs::read(dir.join(&o.path)).unwrap();
        let m = Module::parse(&file).unwrap_or_else(|e| panic!("{}: parse: {e:?}", o.id));
        check(&m, o, "unsigned", &mut problems);
        if m.signature.is_some() {
            problems.push(format!("{}: a signature on the unsigned file", o.id));
        }

        let signed = std::fs::read(dir.join(&o.signed_path)).unwrap();
        let s = Module::parse(&signed).unwrap_or_else(|e| panic!("{}: signed: {e:?}", o.id));
        check(&s, o, "signed", &mut problems);
        let ok = s.signature.as_ref().is_some_and(|sig| {
            sig.signed_len == o.signed_len
                && sig.data.len() == o.sig_len
                && sig.info.violations().is_empty()
        });
        if !ok || s.image != file.as_slice() {
            problems.push(format!(
                "{}: signature {:?}",
                o.id,
                s.signature.map(|x| x.info)
            ));
        }
        modinfo += o.modinfo.len();
        versions += o.versions.len();
        ext += o.ext.len();
    }
    println!(
        "objects {} modinfo {modinfo} versions {versions} extended {ext}",
        objects.len()
    );
    assert!(
        problems.is_empty(),
        "{} differences:\n{}",
        problems.len(),
        problems.join("\n")
    );
}
