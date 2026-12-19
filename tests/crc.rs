//! Rows `crc.explain`, `vermagic.same`.
#![allow(
    unknown_lints,
    clippy::assert_is_empty,
    clippy::cast_possible_truncation,
    clippy::doc_markdown
)]
mod common;
use common::*;
use kmodkit::crc::{Verdict, explain, same_magic};
use kmodkit::{Class, Endian, Symvers, Versions};

#[test]
fn crc_explain() {
    let f = ALL[0];
    let text = "0x11111111\tprintk\tvmlinux\tEXPORT_SYMBOL\t\n0x22222222\tkmalloc\tvmlinux\tEXPORT_SYMBOL\t\n0x33333333\tdup\tvmlinux\tEXPORT_SYMBOL_GPL\t\n0x44444444\tdup\tother\tEXPORT_SYMBOL\t\n0x55555555\tmodule_layout\tvmlinux\tEXPORT_SYMBOL\t\n";
    let kernel = Symvers::parse(text).unwrap();
    let b = versions(
        f,
        &[
            (0x1111_1111, "printk"),          // match
            (0x2222_2220, "kmalloc"),         // mismatch
            (0x9, "gone"),                    // not exported
            (0x3333_3333, "dup"),             // ambiguous in the kernel list, first listing used
            (0x7, "printk"),                  // shadowed: the loader stops at the first printk
            (0x1_5555_5555, "module_layout"), // wider than 32 bits: never equal
        ],
    );
    let v = Versions::parse(&b, Class::Elf64, Endian::Little).unwrap();
    let ex = explain(&v.entries, &kernel);
    assert_eq!(ex.shadowed, 1);
    assert_eq!(ex.findings.len(), 5);
    assert!(matches!(ex.findings[0].verdict, Verdict::Match(e) if e.crc == 0x1111_1111));
    assert!(
        matches!(ex.findings[1].verdict, Verdict::Mismatch { module_crc: 0x2222_2220, export } if export.crc == 0x2222_2222)
    );
    assert_eq!(ex.findings[2].verdict, Verdict::NotExported);
    assert!(matches!(ex.findings[3].verdict, Verdict::Match(_)));
    assert!(ex.findings[3].ambiguous);
    assert!(!ex.findings[0].ambiguous);
    assert!(matches!(
        ex.findings[4].verdict,
        Verdict::Mismatch {
            module_crc: 0x1_5555_5555,
            ..
        }
    ));
    assert_eq!(ex.mismatches().count(), 2);
    // nothing imported: nothing to say
    assert!(explain(&[], &kernel).findings.is_empty());
}

#[test]
fn vermagic_same() {
    let m = "6.12.0-1 SMP preempt mod_unload ";
    // with CRCs the release word is skipped
    assert!(same_magic(m, "6.12.5-2 SMP preempt mod_unload ", true));
    assert!(!same_magic(m, "6.12.5-2 SMP mod_unload ", true));
    // without CRCs the whole string must match
    assert!(!same_magic(m, "6.12.5-2 SMP preempt mod_unload ", false));
    assert!(same_magic(m, m, false));
    // strings with no space: the whole string is the skipped release, so both sides compare as empty
    assert!(same_magic("a", "b", true));
    assert!(!same_magic("a", "b", false));
    assert!(same_magic("", "", true));
}
