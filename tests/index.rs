//! Rows `index.dep`, `index.alias`, `index.symbols`.
#![allow(
    unknown_lints,
    clippy::assert_is_empty,
    clippy::cast_possible_truncation,
    clippy::doc_markdown
)]
use kmodkit::Error;
use kmodkit::index::{parse_alias, parse_dep, parse_symbols};

#[test]
fn index_dep() {
    let t = "kernel/a.ko.zst: kernel/b.ko.zst kernel/c.ko.zst\nkernel/b.ko.zst:\nkernel/c.ko.zst: kernel/b.ko.zst\n";
    let d = parse_dep(t).unwrap();
    assert_eq!(d.len(), 3);
    assert_eq!(
        (d[0].path, d[0].deps.clone()),
        (
            "kernel/a.ko.zst",
            vec!["kernel/b.ko.zst", "kernel/c.ko.zst"]
        )
    );
    assert!(d[1].deps.is_empty());
    assert_eq!(parse_dep("").unwrap().len(), 0);
    assert_eq!(parse_dep("a.ko:\n\n\nb.ko:\n").unwrap().len(), 2);
    assert_eq!(
        parse_dep("nocolon\n").unwrap_err(),
        Error::BadLine(1, "no ':'")
    );
    assert_eq!(
        parse_dep("a.ko:\n: x\n").unwrap_err(),
        Error::BadLine(2, "empty path")
    );
}

#[test]
fn index_alias() {
    let t = "# Aliases extracted from modules themselves.\nalias pci:v00001234d* foo\nalias usb:v1 bar\n";
    let a = parse_alias(t).unwrap();
    assert_eq!(a.len(), 2);
    assert_eq!((a[0].pattern, a[0].module), ("pci:v00001234d*", "foo"));
    for bad in ["alias onlyone\n", "aliasx a b\n", "alias  b\n"] {
        assert!(
            matches!(parse_alias(bad), Err(Error::BadLine(1, _))),
            "{bad:?}"
        );
    }
    assert_eq!(parse_alias("# c\n").unwrap().len(), 0);
    let spaced = parse_alias("alias platform:Fixed MDIO bus fixed_phy\n").unwrap();
    assert_eq!(
        (spaced[0].pattern, spaced[0].module),
        ("platform:Fixed MDIO bus", "fixed_phy")
    );
}

#[test]
fn index_symbols() {
    let t = "# Aliases for symbols, used by symbol_request().\nalias symbol:foo_init foo\nalias symbol:bar bar2\n";
    let s = parse_symbols(t).unwrap();
    assert_eq!((s[0].pattern, s[0].module), ("foo_init", "foo"));
    assert_eq!(s.len(), 2);
    assert_eq!(
        parse_symbols("alias pci:x foo\n").unwrap_err(),
        Error::BadLine(1, "pattern lacks `symbol:`")
    );
    assert_eq!(
        parse_symbols("# c\n\nalias x y\n").unwrap_err(),
        Error::BadLine(3, "pattern lacks `symbol:`")
    );
}
