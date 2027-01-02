//! `kmodkit info --json` and `kmodkit plan --json`: the exact lines and exit codes, on crafted files and folders.
#![allow(
    unknown_lints,
    clippy::assert_is_empty,
    clippy::cast_possible_truncation,
    clippy::doc_markdown
)]
mod common;
use common::*;

use std::path::{Path, PathBuf};
use std::process::Command;

fn fresh(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("json_{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Exit code, standard output, standard error; run in `dir` so that paths can be given bare.
fn run(dir: &Path, args: &[&str]) -> (Option<i32>, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_kmodkit"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    (
        o.status.code(),
        String::from_utf8(o.stdout).unwrap(),
        String::from_utf8(o.stderr).unwrap(),
    )
}

fn ko(f: Fmt, modinfo: &[u8]) -> Vec<u8> {
    build_elf(f, 1, &[sec(".modinfo", modinfo.to_vec())])
}

#[test]
fn cli_info_json() {
    let dir = fresh("info");
    let full = b"name=demo\0vermagic=6.1.0 SMP \0depends=b,,a\0softdep=pre: x post: y\0softdep=z\0\
                 firmware=d/one.bin\0firmware=two.bin\0alias=pci:v*\0alias=a\"b\\c\n\x01d\xc3\xa9\0license=GPL\0";
    std::fs::write(dir.join("full.ko"), ko(ALL[0], full)).unwrap();
    std::fs::write(dir.join("bare.ko"), ko(ALL[3], b"license=GPL\0depends=\0")).unwrap();
    let (code, out, err) = run(&dir, &["info", "--json", "full.ko", "bare.ko"]);
    assert_eq!((code, err.as_str()), (Some(0), ""));
    assert_eq!(
        out,
        concat!(
            r#"{"format":1,"path":"full.ko","class":64,"endian":"little","machine":62,"name":"demo","vermagic":"6.1.0 SMP ","depends":["b","a"],"softdep":["pre: x post: y","z"],"firmware":["d/one.bin","two.bin"],"alias":["pci:v*","a\"b\\c\n\u0001dé"]}"#,
            "\n",
            r#"{"format":1,"path":"bare.ko","class":32,"endian":"big","machine":3,"name":null,"vermagic":null,"depends":[],"softdep":[],"firmware":[],"alias":[]}"#,
            "\n",
        )
    );
}

#[test]
fn cli_info_json_name_from_struct_module() {
    let dir = fresh("this_module");
    // `state` and a two-word `list_head` take 24 bytes on ELF64; the name field follows.
    let mut this = vec![0u8; 24];
    this.extend_from_slice(b"from_struct\0");
    this.resize(128, 0);
    let file = build_elf(ALL[0], 1, &[sec(".gnu.linkonce.this_module", this)]);
    std::fs::write(dir.join("m.ko"), file).unwrap();
    let (code, out, _) = run(&dir, &["info", "--json", "m.ko"]);
    assert_eq!(code, Some(0));
    assert!(out.contains(r#""name":"from_struct","#), "{out}");
}

#[test]
fn cli_info_json_refusals() {
    let dir = fresh("refuse");
    std::fs::write(dir.join("good.ko"), ko(ALL[0], b"name=g\0")).unwrap();
    std::fs::write(dir.join("junk.ko"), b"not an elf").unwrap();
    std::fs::write(dir.join("zip.ko.gz"), [0x1f, 0x8b, 8, 0, 0, 0, 0, 0]).unwrap();
    std::fs::write(dir.join("latin.ko"), ko(ALL[0], b"firmware=a\xff\0")).unwrap();
    let (code, out, _) = run(
        &dir,
        &[
            "info",
            "--json",
            "junk.ko",
            "zip.ko.gz",
            "latin.ko",
            "absent.ko",
            "good.ko",
        ],
    );
    assert_eq!(code, Some(1));
    let lines: Vec<_> = out.lines().collect();
    assert_eq!(lines.len(), 5, "{out}");
    for (line, path, why) in [
        (lines[0], "junk.ko", "ELF"),
        (lines[1], "zip.ko.gz", "gzip-compressed"),
        (lines[2], "latin.ko", "a firmware value is not UTF-8"),
        (lines[3], "absent.ko", ""),
    ] {
        let head = format!(r#"{{"format":1,"path":"{path}","error":""#);
        assert!(line.starts_with(&head) && line.contains(why), "{line}");
        assert!(line.ends_with("\"}"), "{line}");
    }
    assert!(lines[4].contains(r#""name":"g""#), "{out}");
}

#[test]
fn cli_info_json_line_is_bounded() {
    let dir = fresh("long");
    // 2 MiB of control bytes become 12 MiB of escapes.
    let mut info = b"alias=".to_vec();
    info.extend(std::iter::repeat_n(1u8, 2 << 20));
    info.extend_from_slice(b"\0alias=x\0");
    std::fs::write(dir.join("big.ko"), ko(ALL[0], &info)).unwrap();
    let (code, out, _) = run(&dir, &["info", "--json", "big.ko"]);
    assert_eq!(code, Some(1));
    assert_eq!(
        out,
        "{\"format\":1,\"path\":\"big.ko\",\"error\":\"output longer than 8388608 bytes\"}\n"
    );
}

#[test]
fn cli_json_usage() {
    let dir = fresh("usage");
    for args in [
        &["info", "--json"][..],
        &["info", "--json", "--oops", "a.ko"],
        &["plan"],
        &["plan", "--json"],
        &["plan", "--json", "--module", "a"],
        &["plan", "--json", "--dir"],
        &["plan", "--json", "--dir", ".", "--dir", "."],
        &["plan", "--json", "--dir", ".", "--module"],
        &["plan", "--json", "--dir", ".", "extra"],
        &["plan", "--json", "--dir", ".", "--other", "x"],
        &["plan", "--json", "--dir", ""],
    ] {
        let (code, out, err) = run(&dir, args);
        assert_eq!((code, out.as_str()), (Some(2), ""), "{args:?}");
        assert!(err.starts_with("usage:"), "{err}");
    }
}

fn folder(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = fresh(name);
    for (file, text) in files {
        std::fs::write(dir.join(file), text).unwrap();
    }
    dir
}

#[test]
fn cli_plan_json() {
    let dir = folder(
        "plan",
        &[
            (
                "modules.dep",
                "kernel/a-b.ko.gz: kernel/c.ko.gz\nkernel/c.ko.gz:\nkernel/d\"e.ko:\n",
            ),
            ("modules.alias", "alias x:* a_b\n"),
            ("modules.builtin", "kernel/bi.ko\n"),
            ("modules.softdep", "softdep c pre: nowhere d\"e\n"),
        ],
    );
    let (code, out, err) = run(
        &dir,
        &[
            "plan",
            "--json",
            "--dir",
            ".",
            "--modalias",
            "x:1",
            "--module",
            "bi",
            "--module",
            "n\"o",
        ],
    );
    assert_eq!((code, err.as_str()), (Some(0), ""));
    assert_eq!(
        out,
        concat!(
            r#"{"format":1,"modules":[{"name":"d\"e","path":"kernel/d\"e.ko"},{"name":"c","path":"kernel/c.ko.gz"},{"name":"a_b","path":"kernel/a-b.ko.gz"}],"builtin":["bi"],"unknown":["n\"o"],"softdep_missing":["nowhere"],"builtin_firmware":[]}"#,
            "\n"
        )
    );
}

#[test]
fn cli_plan_json_only_dep_is_needed() {
    let dir = folder("only_dep", &[("modules.dep", "a.ko:\n")]);
    let (code, out, _) = run(&dir, &["plan", "--json", "--dir", ".", "--module", "a"]);
    assert_eq!(code, Some(0));
    assert_eq!(
        out,
        "{\"format\":1,\"modules\":[{\"name\":\"a\",\"path\":\"a.ko\"}],\"builtin\":[],\"unknown\":[],\"softdep_missing\":[],\"builtin_firmware\":[]}\n"
    );
}

#[test]
fn cli_plan_json_refusals() {
    // (folder, files, the file the line must name, what it must say)
    type Case<'a> = (&'a str, &'a [(&'a str, &'a str)], &'a str, &'a str);
    let cases: &[Case<'_>] = &[
        ("nodep", &[("modules.alias", "")], "modules.dep", "missing"),
        (
            "cycle",
            &[("modules.dep", "a.ko: b.ko\nb.ko: a.ko\n")],
            "modules.dep",
            "dependency cycle",
        ),
        (
            "escape",
            &[("modules.dep", "a.ko: ../../b.ko\n../../b.ko:\n")],
            "modules.dep",
            "not inside the folder",
        ),
        (
            "badalias",
            &[("modules.dep", "a.ko:\n"), ("modules.alias", "junk\n")],
            "modules.alias",
            "line 1",
        ),
    ];
    for (name, files, file, why) in cases {
        let dir = folder(name, files);
        let (code, out, _) = run(&dir, &["plan", "--json", "--dir", ".", "--module", "a"]);
        assert_eq!(code, Some(1), "{name}: {out}");
        assert_eq!(out.lines().count(), 1, "{out}");
        assert!(out.starts_with(r#"{"format":1,"path":""#), "{out}");
        assert!(out.contains(&format!(r#"{file}","error":""#)), "{out}");
        assert!(out.contains(why), "{out}");
    }
    // A directory where a file should be, and bytes that are not text.
    let dir = folder("dirfile", &[("modules.dep", "a.ko:\n")]);
    std::fs::create_dir(dir.join("modules.softdep")).unwrap();
    let (code, out, _) = run(&dir, &["plan", "--json", "--dir", "."]);
    assert_eq!(code, Some(1));
    assert!(out.contains("not a regular file"), "{out}");
    let dir = folder("latin", &[]);
    std::fs::write(dir.join("modules.dep"), b"\xff.ko:\n").unwrap();
    let (code, out, _) = run(&dir, &["plan", "--json", "--dir", "."]);
    assert_eq!(code, Some(1));
    assert!(out.contains("not UTF-8"), "{out}");
    let dir = folder("huge", &[]);
    let file = std::fs::File::create(dir.join("modules.dep")).unwrap();
    file.set_len((32 << 20) + 1).unwrap();
    drop(file);
    let (code, out, _) = run(&dir, &["plan", "--json", "--dir", "."]);
    assert_eq!(code, Some(1));
    assert!(out.contains("larger than 33554432 bytes"), "{out}");
}

#[test]
fn cli_plan_json_builtin_modinfo() {
    let dir = folder(
        "builtin",
        &[
            ("modules.dep", "a.ko:\n"),
            ("modules.builtin", "kernel/drivers/x-hci.ko\n"),
        ],
    );
    std::fs::write(
        dir.join("modules.builtin.modinfo"),
        b"x_hci.author=\xff\0x_hci.alias=pci:v*\0x_hci.firmware=a\"b.bin\0ccp.alias=pci:v1*\0ccp.firmware=amd/s.bin\0",
    )
    .unwrap();
    let args = ["plan", "--json", "--dir", ".", "--modalias", "pci:v1"];
    let (code, out, err) = run(&dir, &args);
    assert_eq!((code, err.as_str()), (Some(0), ""));
    assert_eq!(
        out,
        concat!(
            r#"{"format":1,"modules":[],"builtin":["x_hci","ccp"],"unknown":[],"softdep_missing":[],"builtin_firmware":[{"module":"x_hci","firmware":"a\"b.bin"},{"module":"ccp","firmware":"amd/s.bin"}]}"#,
            "\n"
        )
    );
    std::fs::remove_file(dir.join("modules.builtin.modinfo")).unwrap();
    std::fs::create_dir(dir.join("modules.builtin.modinfo")).unwrap();
    let (code, out, _) = run(&dir, &args);
    assert_eq!(code, Some(1));
    assert!(
        out.contains(r#"modules.builtin.modinfo","error":"not a regular file""#),
        "{out}"
    );
}

#[test]
fn cli_plan_json_line_is_bounded() {
    let dir = folder("long_plan", &[("modules.dep", "a.ko:\n")]);
    // A 12 MiB name of control bytes becomes 72 MiB of escapes.
    let mut file = vec![1u8; 12 << 20];
    file.extend_from_slice(b".alias=q\0");
    std::fs::write(dir.join("modules.builtin.modinfo"), file).unwrap();
    let (code, out, _) = run(&dir, &["plan", "--json", "--dir", ".", "--modalias", "q"]);
    assert_eq!(code, Some(1));
    assert_eq!(
        out,
        "{\"format\":1,\"path\":\".\",\"error\":\"output longer than 67108864 bytes\"}\n"
    );
}

#[test]
fn cli_info_json_scalars_are_bounded() {
    let dir = fresh("long_scalar");
    // `name` and `vermagic` are bounded like the arrays.
    for tag in ["name", "vermagic"] {
        let mut info = format!("{tag}=").into_bytes();
        info.extend(std::iter::repeat_n(1u8, 2 << 20));
        info.push(0);
        std::fs::write(dir.join("big.ko"), ko(ALL[0], &info)).unwrap();
        let (code, out, _) = run(&dir, &["info", "--json", "big.ko"]);
        assert_eq!(code, Some(1), "{tag}");
        assert_eq!(
            out,
            "{\"format\":1,\"path\":\"big.ko\",\"error\":\"output longer than 8388608 bytes\"}\n"
        );
    }
}
