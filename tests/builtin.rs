//! Rows `modinfo.builtin`, `builtin.list`, `builtin.hostile`. The inputs are written here from
//! `docs/facts-modules.md` §11.
#![allow(clippy::doc_markdown)]

use kmodkit::Error;
use kmodkit::builtin::{BuiltinModinfo, module_name, parse_builtin};

/// `module.tag=value\0` strings.
fn emit(strings: &[(&str, &str, &str)]) -> Vec<u8> {
    let mut out = Vec::new();
    for (module, tag, value) in strings {
        out.extend_from_slice(format!("{module}.{tag}={value}\0").as_bytes());
    }
    out
}

fn sample() -> Vec<u8> {
    emit(&[
        ("ext4", "license", "GPL"),
        ("ext4", "file", "fs/ext4/ext4"),
        ("ext4", "alias", "fs-ext4"),
        ("nf_conntrack", "parm", "acct:Enable accounting. (bool)"),
        ("ext4", "alias", "ext3"),
        ("nf_conntrack", "license", "GPL v2"),
    ])
}

#[test]
fn modinfo_builtin() {
    let data = sample();
    let b = BuiltinModinfo::parse(&data).unwrap();
    assert_eq!(b.entries().len(), 6);
    assert_eq!(b.modules(), [&b"ext4"[..], b"nf_conntrack"]);
    let ext4 = b.module("ext4").unwrap();
    assert_eq!(ext4.license(), Some("GPL"));
    assert_eq!(ext4.aliases(), ["fs-ext4", "ext3"]);
    assert_eq!(ext4.entries().len(), 4);
    // Only the first dot separates the module: values keep theirs.
    let nf = b.module("nf_conntrack").unwrap();
    assert_eq!(nf.get("parm"), Some(&b"acct:Enable accounting. (bool)"[..]));
    assert_eq!(nf.license(), Some("GPL v2"));
    assert!(b.module("ext").is_none());
    assert_eq!(
        (b.without_module, b.without_equals, b.unterminated_tail),
        (0, 0, false)
    );

    // Padding NULs, strings that lack a part, and a last string without its NUL.
    let odd = b"\0\0a.x=1\0\0\0nodot=a.b\0.y=2\0plain\0a.noequals\0a.z=3";
    let b = BuiltinModinfo::parse(odd).unwrap();
    assert_eq!(b.entries().len(), 2);
    assert_eq!((b.without_module, b.without_equals), (3, 1));
    assert!(b.unterminated_tail);
    assert_eq!(b.module("a").unwrap().get("z"), Some(&b"3"[..]));
}

#[test]
fn builtin_list() {
    let text = "kernel/fs/ext4/ext4.ko\n\nkernel/drivers/char/hw_random/rng-core.ko\n";
    let list = parse_builtin(text).unwrap();
    assert_eq!(
        list,
        [
            "kernel/fs/ext4/ext4.ko",
            "kernel/drivers/char/hw_random/rng-core.ko"
        ]
    );
    assert_eq!(module_name(list[1]), "rng_core");
    assert_eq!(module_name("a-b/c-d.ko.zst"), "c_d");
    assert_eq!(module_name("plain"), "plain");
    for bad in ["kernel/a.ko\n/abs.ko\n", "kernel/a.ko\n# c\n"] {
        assert_eq!(
            parse_builtin(bad).unwrap_err(),
            Error::BadLine(2, "not a module path")
        );
    }
}

#[test]
fn builtin_hostile() {
    let data = sample();
    for n in 0..=data.len() {
        let _ = BuiltinModinfo::parse(&data[..n]).unwrap().modules();
    }
    for i in 0..data.len() {
        for v in [0, b'.', b'=', 0xFF] {
            let mut d = data.clone();
            d[i] = v;
            let b = BuiltinModinfo::parse(&d).unwrap();
            for m in b.modules() {
                if let Ok(m) = std::str::from_utf8(m) {
                    assert!(b.module(m).is_some());
                }
            }
        }
    }
    // One string over the cap, whether or not the strings are well formed.
    let many = b"a\0".repeat((1 << 20) + 1);
    assert_eq!(
        BuiltinModinfo::parse(&many).unwrap_err(),
        Error::TooLarge("builtin modinfo strings")
    );
    assert!(BuiltinModinfo::parse(&many[..2 << 20]).is_ok());
}
