//! Rows `module.open`, `module.hostile`.
#![allow(
    unknown_lints,
    clippy::assert_is_empty,
    clippy::cast_possible_truncation,
    clippy::doc_markdown
)]
mod common;
use common::*;
use kmodkit::{Error, Module, Warning};

#[test]
fn module_open() {
    for f in ALL {
        let file = module_file(f);
        let m = Module::parse(&file).unwrap();
        assert!(m.warnings.is_empty(), "{:?}", m.warnings);
        assert!(m.signature.is_none());
        let mi = m.modinfo.as_ref().unwrap();
        assert_eq!(mi.license(), Some("GPL"));
        assert_eq!(mi.depends().unwrap(), ["a", "b"]);
        let v = m.versions.as_ref().unwrap();
        assert_eq!(v.entries.len(), 2);
        assert_eq!(v.entries[1].name, b"module_layout");
        assert!(m.ext_versions.is_none());
        // signed: the trailer is split off and the ELF read from the signed bytes only
        let s = sign_pkcs7(file.clone(), &[0xEE; 64]);
        let m = Module::parse(&s).unwrap();
        let t = m.signature.unwrap();
        assert_eq!((t.signed_len, t.data.len()), (file.len(), 64));
        assert_eq!(m.image, &file[..]);
        assert_eq!(m.modinfo.unwrap().license(), Some("GPL"));
    }
    // extended versions alongside basic ones
    let f = ALL[0];
    let file = build_elf(
        f,
        1,
        &[
            sec(".modinfo", modinfo(&[("name", "x")], 0)),
            sec("__version_ext_crcs", ext_crcs(f, &[1, 2])),
            sec("__version_ext_names", ext_names(&["a", "b"])),
        ],
    );
    let m = Module::parse(&file).unwrap();
    assert_eq!(m.ext_versions.unwrap().len(), 2);
    assert!(m.versions.is_none());
    assert_eq!(m.warnings, [Warning::MissingThisModule]);
    // only one half of the extended pair
    let half = build_elf(
        f,
        1,
        &[
            sec(".modinfo", modinfo(&[("name", "x")], 0)),
            sec("__version_ext_crcs", ext_crcs(f, &[1])),
        ],
    );
    let m = Module::parse(&half).unwrap();
    assert!(m.ext_versions.is_none());
    assert!(m.warnings.contains(&Warning::HalfExtendedVersions));
    // no .modinfo, odd .modinfo
    let none = build_elf(f, 1, &[]);
    assert!(
        Module::parse(&none)
            .unwrap()
            .warnings
            .contains(&Warning::MissingModinfo)
    );
    let odd = build_elf(f, 1, &[sec(".modinfo", b"junk\0a=b\0".to_vec())]);
    assert!(
        Module::parse(&odd)
            .unwrap()
            .warnings
            .contains(&Warning::OddModinfo)
    );
    // refusals: not ET_REL, two .modinfo
    assert_eq!(
        Module::parse(&build_elf(f, 2, &[])).unwrap_err(),
        Error::Invalid("not a relocatable object (ET_REL)")
    );
    let two = build_elf(f, 1, &[sec(".modinfo", vec![]), sec(".modinfo", vec![])]);
    assert_eq!(
        Module::parse(&two).unwrap_err(),
        Error::Invalid("more than one .modinfo section")
    );
}

#[test]
fn module_hostile() {
    let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut rnd = move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    for f in ALL {
        let base = sign_pkcs7(module_file(f), &[3; 20]);
        for n in 0..base.len() {
            let _ = Module::parse(&base[..n]);
        }
        for _ in 0..3000 {
            let mut m = base.clone();
            for _ in 0..=(rnd() % 4) {
                let i = (rnd() as usize) % m.len();
                m[i] = (rnd() & 0xff) as u8;
            }
            if let Ok(module) = Module::parse(&m) {
                let _ = module
                    .modinfo
                    .as_ref()
                    .map(|i| (i.name(), i.depends(), i.aliases()));
            }
        }
    }
}

/// The loader reads the first version section with `SHF_ALLOC`; `kmod` clears the flag to strip one.
#[test]
fn module_versions_need_alloc() {
    for f in ALL {
        let table = |crc, flags| {
            let mut s = sec("__versions", versions(f, &[(crc, "printk")]));
            s.flags = flags;
            s
        };
        let stripped = build_elf(f, 1, &[table(1, 0)]);
        assert!(Module::parse(&stripped).unwrap().versions.is_none());
        let two = build_elf(f, 1, &[table(1, 0), table(2, 2), table(3, 2)]);
        let m = Module::parse(&two).unwrap();
        assert_eq!(m.imports().unwrap()[0].crc_word, 2);
    }
}

/// A current kernel compares the extended table when there is one.
#[test]
fn module_imports_prefer_extended() {
    for f in ALL {
        let file = build_elf(
            f,
            1,
            &[
                sec("__versions", versions(f, &[(2, "module_layout")])),
                sec("__version_ext_crcs", ext_crcs(f, &[2, 1])),
                sec(
                    "__version_ext_names",
                    ext_names(&["module_layout", "printk"]),
                ),
            ],
        );
        let imports = Module::parse(&file).unwrap().imports().unwrap();
        assert_eq!(imports.len(), 2);
        assert_eq!((imports[1].name, imports[1].crc_word), (&b"printk"[..], 1));
    }
}
