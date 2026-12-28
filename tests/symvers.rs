//! Row `symvers.parse`.
#![allow(
    unknown_lints,
    clippy::assert_is_empty,
    clippy::cast_possible_truncation,
    clippy::doc_markdown
)]
use kmodkit::{Error, Symvers};

const SAMPLE: &str = "0x12345678\tprintk\tvmlinux\tEXPORT_SYMBOL\t\n0x0000abcd\tfoo_gpl\tfoo\tEXPORT_SYMBOL_GPL\tMY_NS\n";

#[test]
fn symvers_parse() {
    let s = Symvers::parse(SAMPLE).unwrap();
    assert_eq!(s.exports().len(), 2);
    let p = s.lookup("printk").next().unwrap();
    assert_eq!(
        (p.crc, p.module, p.gpl_only, p.namespace),
        (0x1234_5678, "vmlinux", false, "")
    );
    let g = s.lookup("foo_gpl").next().unwrap();
    assert_eq!(
        (g.crc, g.module, g.gpl_only, g.namespace),
        (0xabcd, "foo", true, "MY_NS")
    );
    assert_eq!(s.lookup("zzz").count(), 0);
    // no final newline, empty input, a repeated name, an unknown kind (skipped and listed)
    assert_eq!(
        Symvers::parse("0x1\ta\tm\tEXPORT_SYMBOL\t")
            .unwrap()
            .exports()
            .len(),
        1
    );
    assert_eq!(Symvers::parse("").unwrap().exports().len(), 0);
    let dup = Symvers::parse("0x1\ta\tm\tEXPORT_SYMBOL\t\n0x2\ta\tn\tEXPORT_SYMBOL\t\n").unwrap();
    assert_eq!(dup.lookup("a").count(), 2);
    let odd =
        Symvers::parse("0x1\ta\tm\tEXPORT_SYMBOL_FUTURE\t\n0x2\tb\tm\tEXPORT_SYMBOL\t\n").unwrap();
    assert_eq!(odd.unknown_kind_lines, [1]);
    assert_eq!(odd.exports().len(), 1);
    // crc without 0x, uppercase
    assert_eq!(
        Symvers::parse("DEADBEEF\ta\tm\tEXPORT_SYMBOL\t\n")
            .unwrap()
            .exports()[0]
            .crc,
        0xdead_beef
    );
    // refused lines carry their number
    for (text, line) in [
        ("0x1\ta\tm\n", 1),
        ("0x1\ta\tm\tEXPORTED\n", 1),
        ("0x1\ta\tm\tEXPORT_SYMBOL\t\n\n", 2),
        ("0x1\t\tm\tEXPORT_SYMBOL\t\n", 1),
        ("0x1\ta\t\tEXPORT_SYMBOL\t\n", 1),
        ("0xzz\ta\tm\tEXPORT_SYMBOL\t\n", 1),
        ("0x100000000\ta\tm\tEXPORT_SYMBOL\t\n", 1),
        ("0x1\ta\tm\tEXPORT_SYMBOL\t\nbad\n", 2),
    ] {
        match Symvers::parse(text) {
            Err(Error::BadLine(n, _)) => assert_eq!(n, line, "{text:?}"),
            other => panic!("{text:?}: {other:?}"),
        }
    }
}

/// The orders `write_dump` used at v4.19 and v5.4.
#[test]
fn symvers_old_orders() {
    let v419 =
        "0x00000001\tprintk\tvmlinux\tEXPORT_SYMBOL\n0x00000002\ta\tm\tEXPORT_UNUSED_SYMBOL_GPL\n";
    let s = Symvers::parse(v419).unwrap();
    let got: Vec<_> = s
        .exports()
        .iter()
        .map(|e| (e.name, e.module, e.gpl_only, e.namespace))
        .collect();
    assert_eq!(
        got,
        [("printk", "vmlinux", false, ""), ("a", "m", true, "")]
    );
    let v54 =
        "0x00000001\tprintk\t\tvmlinux\tEXPORT_SYMBOL\n0x00000002\ta\tNS\tm\tEXPORT_SYMBOL_GPL\n";
    let s = Symvers::parse(v54).unwrap();
    let got: Vec<_> = s
        .exports()
        .iter()
        .map(|e| (e.name, e.module, e.gpl_only, e.namespace))
        .collect();
    assert_eq!(
        got,
        [("printk", "vmlinux", false, ""), ("a", "m", true, "NS")]
    );
    assert!(s.unknown_kind_lines.is_empty());
}

/// A namespace that looks like an export kind does not make a current line read as the v5.4 order.
#[test]
fn symvers_namespace_like_a_kind() {
    let s = Symvers::parse("0x1\ta\tm\tEXPORT_SYMBOL\tEXPORT_NS\n").unwrap();
    let got: Vec<_> = s
        .exports()
        .iter()
        .map(|e| (e.module, e.namespace))
        .collect();
    assert_eq!(got, [("m", "EXPORT_NS")]);
}
