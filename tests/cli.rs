//! The `kmodkit` command: what it prints and the exit codes it returns, on synthetic files.
#![allow(
    unknown_lints,
    clippy::assert_is_empty,
    clippy::cast_possible_truncation,
    clippy::doc_markdown
)]
mod common;
use common::*;

use std::path::PathBuf;
use std::process::Command;

fn file(name: &str, data: &[u8]) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::write(&path, data).unwrap();
    path
}

/// Exit code, standard output, standard error.
fn run(args: &[&std::ffi::OsStr]) -> (Option<i32>, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_kmodkit"))
        .args(args)
        .output()
        .unwrap();
    (
        o.status.code(),
        String::from_utf8(o.stdout).unwrap(),
        String::from_utf8(o.stderr).unwrap(),
    )
}

#[test]
fn cli_version_help_and_usage() {
    let version = format!("kmodkit {}\n", env!("CARGO_PKG_VERSION"));
    for flag in ["--version", "-V"] {
        assert_eq!(
            run(&[flag.as_ref()]),
            (Some(0), version.clone(), String::new())
        );
    }
    for flag in ["--help", "-h"] {
        let (code, out, err) = run(&[flag.as_ref()]);
        assert_eq!((code, err.as_str()), (Some(0), ""));
        assert!(out.starts_with("usage: kmodkit info"), "{out}");
    }
    let (code, out, err) = run(&[]);
    assert_eq!((code, out.as_str()), (Some(2), ""));
    assert!(err.starts_with("usage:"), "{err}");
}

#[test]
fn cli_info() {
    let ko = file("cli_info.ko", &module_file(ALL[0]));
    let (code, out, err) = run(&["info".as_ref(), ko.as_os_str()]);
    assert_eq!((code, err.as_str()), (Some(0), ""));
    for line in [
        "class: Elf64  endian: Little  machine: 62",
        "name: -",
        "license: GPL",
        "vermagic: 6.12.0 SMP mod_unload",
        "depends: a,b",
        "versions: 2",
        "signature: none",
        "exports: 0",
    ] {
        assert!(out.lines().any(|l| l == line), "{line}: {out}");
    }

    let missing = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("cli_absent.ko");
    let (code, out, err) = run(&["info".as_ref(), missing.as_os_str()]);
    assert_eq!((code, out.as_str()), (Some(2), ""));
    assert!(err.contains("cli_absent.ko"), "{err}");
}

#[test]
fn cli_explain() {
    let ko = file("cli_explain.ko", &module_file(ALL[0]));
    let explain = |name: &str, table: &str| {
        let sv = file(name, table.as_bytes());
        run(&["explain".as_ref(), ko.as_os_str(), sv.as_os_str()])
    };
    let line = |crc: &str, name: &str| format!("{crc}\t{name}\tvmlinux\tEXPORT_SYMBOL\t\n");

    let same = line("0x12345678", "printk") + &line("0xdeadbeef", "module_layout");
    assert_eq!(
        explain("cli_same.symvers", &same),
        (Some(0), String::new(), String::new())
    );

    let (code, out, err) = explain("cli_other.symvers", &line("0x00000001", "printk"));
    assert_eq!((code, err.as_str()), (Some(1), ""));
    assert_eq!(
        out,
        "disagrees about version of symbol printk: module 0x12345678, kernel 0x00000001\n\
         not exported by this kernel: module_layout\n"
    );

    let (code, _, err) = explain("cli_bad.symvers", "nonsense\n");
    assert_eq!(code, Some(2));
    assert!(err.contains("cli_bad.symvers: line 1"), "{err}");
}
