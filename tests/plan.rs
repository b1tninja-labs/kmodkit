//! `plan::plan` and `index::parse_softdep` on hand-written folder files.

use kmodkit::index::parse_softdep;
use kmodkit::plan::{
    MAX_BUILTINS, MAX_REQUESTS, MAX_SOFT, MAX_SOFT_WORDS, Plan, PlanError, Request, Texts, plan,
};
use std::fmt::Write as _;

const DEP: &str = "\
kernel/fs/top.ko: kernel/lib/low-one.ko kernel/lib/mid.ko
kernel/lib/mid.ko: kernel/lib/low-one.ko
kernel/lib/low-one.ko:
kernel/crypto/gen.ko.gz:
kernel/x/pre.ko: kernel/x/pre_dep.ko
kernel/x/pre_dep.ko:
kernel/x/after.ko:
";

const ALIAS: &str = "\
# Aliases extracted from modules themselves.
alias pci:v00008086d*sv*sd*bc02sc00i* top
alias crc32c gen
alias usb:v1D6Bp00[0-2]?d* mid
alias usb:v1D6B* after
alias fs-top top
alias onboard built_alias
";

const BUILTIN: &str = "kernel/lib/built-in.ko\nkernel/drivers/built_alias.ko\n";

fn run(softdep: &str, requests: &[Request<'_>]) -> Result<Plan, PlanError> {
    plan(
        &Texts {
            dep: DEP,
            alias: ALIAS,
            builtin: BUILTIN,
            builtin_modinfo: b"",
            softdep,
        },
        requests,
    )
}

fn names(p: &Plan) -> Vec<&str> {
    p.modules.iter().map(|m| m.name.as_str()).collect()
}

#[test]
fn plan_load_order() {
    // The line of `top` lists `low-one` before `mid`, and `mid` needs `low-one`; the other order works too.
    let p = run("", &[Request::Module("top")]).unwrap();
    assert_eq!(names(&p), ["low_one", "mid", "top"]);
    assert_eq!(p.modules[0].path, "kernel/lib/low-one.ko");
    let reversed = "a.ko: c.ko b.ko\nb.ko: c.ko\nc.ko:\n";
    for dep in [reversed, "c.ko:\nb.ko: c.ko\na.ko: b.ko c.ko\n"] {
        let texts = Texts {
            dep,
            alias: "",
            builtin: "",
            builtin_modinfo: b"",
            softdep: "",
        };
        let p = plan(&texts, &[Request::Module("a")]).unwrap();
        assert_eq!(names(&p), ["c", "b", "a"]);
    }
    // `-` and `_` alike, both ways, each module once.
    let p = run(
        "",
        &[Request::Module("low-one"), Request::Module("low_one")],
    )
    .unwrap();
    assert_eq!(names(&p), ["low_one"]);
    // Nothing asked, nothing chosen.
    assert_eq!(run("", &[]).unwrap(), Plan::default());
}

#[test]
fn plan_builtin_and_unknown() {
    let p = run(
        "",
        &[
            Request::Module("built_in"),
            Request::Module("built-in"),
            Request::Module("no-such"),
            Request::Module("crc32c"),
            Request::Modalias("nothing:at:all"),
            Request::Modalias("onboard"),
        ],
    )
    .unwrap();
    assert_eq!(names(&p), [] as [&str; 0]);
    assert_eq!(p.builtin, ["built_in", "built_alias"]);
    // A `--module` is a name, not an alias.
    assert_eq!(p.unknown, ["no-such", "crc32c", "nothing:at:all"]);
}

#[test]
fn plan_modalias() {
    let want = |alias: &str| {
        let p = run("", &[Request::Modalias(alias)]).unwrap();
        (
            names(&p).into_iter().map(String::from).collect::<Vec<_>>(),
            p.unknown,
        )
    };
    let all = |v: &[&str]| v.iter().map(ToString::to_string).collect::<Vec<_>>();
    assert_eq!(
        want("pci:v00008086d000015B8sv0sd0bc02sc00i00"),
        (all(&["low_one", "mid", "top"]), vec![])
    );
    // Every pattern that matches counts.
    assert_eq!(
        want("usb:v1D6Bp0002d0606"),
        (all(&["low_one", "mid", "after"]), vec![])
    );
    assert_eq!(want("usb:v1D6Bp0092d0606"), (all(&["after"]), vec![]));
    // The whole string must match, and `-` is `_` on both sides.
    assert_eq!(want("xusb:v1D6B"), (vec![], all(&["xusb:v1D6B"])));
    assert_eq!(want("crc32c9"), (vec![], all(&["crc32c9"])));
    assert_eq!(want("fs_top").0, all(&["low_one", "mid", "top"]));
    assert_eq!(want("fs-top").0, all(&["low_one", "mid", "top"]));
    // A string `modprobe` cannot ask for is unknown, not a failure.
    assert_eq!(want("bad[").1, all(&["bad["]));
    let long = "u".repeat(5000);
    assert_eq!(want(&long).1, vec![long.clone()]);
}

/// `modprobe` reads only a module's first `softdep` line, even when that line holds bare words only.
#[test]
fn plan_softdep_first_line_only() {
    let soft = "softdep top pre: pre\nsoftdep top pre: after\n";
    let p = run(soft, &[Request::Module("top")]).unwrap();
    assert!(names(&p).contains(&"pre") && !names(&p).contains(&"after"));
    let p = run(
        "softdep top crc32c\nsoftdep top pre: after\n",
        &[Request::Module("top")],
    )
    .unwrap();
    assert_eq!(names(&p), ["low_one", "mid", "top"]);
}

#[test]
fn plan_softdeps() {
    let soft = "# c\nsoftdep top pre: crc32c pre gone built-in post: after\n";
    let p = run(soft, &[Request::Module("top")]).unwrap();
    assert_eq!(
        names(&p),
        ["low_one", "mid", "gen", "pre_dep", "pre", "top", "after"]
    );
    assert_eq!(p.softdep_missing, ["gone"]);
    assert_eq!(p.builtin, ["built_in"]);
    // A `post:` name really is put after, even when it was asked for first; `pre:` before.
    let p = run(soft, &[Request::Module("after"), Request::Module("top")]).unwrap();
    assert_eq!(
        names(&p),
        ["low_one", "mid", "gen", "pre_dep", "pre", "top", "after"]
    );
    // Words with neither `pre:` nor `post:` add nothing.
    let p = run("softdep top crc32c gone\n", &[Request::Module("top")]).unwrap();
    assert_eq!(names(&p), ["low_one", "mid", "top"]);
    assert_eq!(p.softdep_missing.len(), 0);
    // A soft dependency's own soft dependencies count.
    let chain = "softdep low_one pre: after\nsoftdep after pre: pre\n";
    let p = run(chain, &[Request::Module("low-one")]).unwrap();
    assert_eq!(names(&p), ["pre_dep", "pre", "after", "low_one"]);
}

#[test]
fn plan_softdep_against_dependencies() {
    // `pre:` of something that needs the module, and a pair that want each other: added, the ordering dropped.
    let soft = "softdep low_one pre: mid\n";
    let p = run(soft, &[Request::Module("low_one")]).unwrap();
    assert_eq!(names(&p), ["low_one", "mid"]);
    let soft = "softdep after pre: gen\nsoftdep gen pre: after\nsoftdep pre pre: pre\n";
    let p = run(soft, &[Request::Module("after"), Request::Module("pre")]).unwrap();
    assert_eq!(names(&p), ["gen", "after", "pre_dep", "pre"]);
}

#[test]
fn plan_cycle() {
    for dep in [
        "a.ko: b.ko\nb.ko: a.ko\n",
        "a.ko: a.ko\n",
        "a.ko: b.ko\nb.ko: c.ko\nc.ko: a.ko\n",
    ] {
        let texts = Texts {
            dep,
            alias: "",
            builtin: "",
            builtin_modinfo: b"",
            softdep: "",
        };
        let e = plan(&texts, &[Request::Module("a")]).unwrap_err();
        assert_eq!(e.file, "modules.dep");
        assert!(e.message.contains("cycle"), "{e}");
    }
}

#[test]
fn plan_refusals() {
    let refused = |dep: &str, alias: &str, builtin: &str, softdep: &str| {
        let texts = Texts {
            dep,
            alias,
            builtin,
            builtin_modinfo: b"",
            softdep,
        };
        plan(&texts, &[Request::Module("a"), Request::Modalias("q")])
            .unwrap_err()
            .file
    };
    // Paths that leave the folder, as a module or as a dependency.
    for path in [
        "/etc/a.ko",
        "../a.ko",
        "x/../../a.ko",
        "x/./a.ko",
        "x//a.ko",
        "x\\a.ko",
        "C/c:a.ko",
        "x/.. /a.ko",
        "x/.../a.ko",
        "a.ko/",
        "a\u{1}.ko",
        ".ko",
    ] {
        let dep = format!("{path}:\n");
        assert_eq!(refused(&dep, "", "", ""), "modules.dep", "{path:?}");
    }
    assert_eq!(refused("a.ko: ../b.ko\n", "", "", ""), "modules.dep");
    assert_eq!(refused("a.ko: b.ko\n", "", "", ""), "modules.dep");
    assert_eq!(refused("a.ko:\nx/a.ko:\n", "", "", ""), "modules.dep");
    assert_eq!(refused("no colon\n", "", "", ""), "modules.dep");
    assert_eq!(refused("a.ko:\n", "junk\n", "", ""), "modules.alias");
    assert_eq!(refused("a.ko:\n", "alias x[ a\n", "", ""), "modules.alias");
    assert_eq!(
        refused("a.ko:\n", "alias q gone\n", "", ""),
        "modules.alias"
    );
    assert_eq!(
        refused("a.ko:\n", "alias [[:a:]] a\n", "", ""),
        "modules.alias"
    );
    assert_eq!(refused("a.ko:\n", "", "/x.ko\n", ""), "modules.builtin");
    assert_eq!(
        refused("a.ko:\n", "", "", "options a b\n"),
        "modules.softdep"
    );
}

#[test]
fn plan_hostile() {
    // A chain far deeper than a recursive walk would survive.
    let n = 100_000;
    let mut dep = String::new();
    for i in 0..n {
        let _ = writeln!(dep, "m{i}.ko: m{}.ko", i + 1);
    }
    let _ = writeln!(dep, "m{n}.ko:");
    let texts = Texts {
        dep: &dep,
        alias: "",
        builtin: "",
        builtin_modinfo: b"",
        softdep: "",
    };
    let p = plan(&texts, &[Request::Module("m0")]).unwrap();
    assert_eq!(p.modules.len(), n + 1);
    assert_eq!(p.modules[0].name, format!("m{n}"));

    // Many stars stay cheap: only the last one is backtracked to.
    let stars = format!("alias {}b a\n", "*a".repeat(2000));
    let texts = Texts {
        dep: "a.ko:\n",
        alias: &stars,
        builtin: "",
        builtin_modinfo: b"",
        softdep: "",
    };
    let query = "a".repeat(4000);
    let p = plan(&texts, &[Request::Modalias(&query)]).unwrap();
    assert_eq!(p.unknown.len(), 1);

    // A long literal after a star costs the product of the lengths, which the total work cap ends.
    let pattern = format!("*{}b", "a".repeat(2000));
    let alias = format!("alias {pattern} a\n").repeat(100);
    let texts = Texts {
        dep: "a.ko:\n",
        alias: &alias,
        builtin: "",
        builtin_modinfo: b"",
        softdep: "",
    };
    let e = plan(&texts, &[Request::Modalias(&query)]).unwrap_err();
    assert!(e.message.contains("too much pattern matching"), "{e}");

    let many = vec![Request::Module("a"); MAX_REQUESTS + 1];
    assert!(run("", &many).is_err());
    let soft = format!("softdep top pre: {}\n", "after ".repeat(MAX_SOFT + 1));
    let e = run(&soft, &[Request::Module("top")]).unwrap_err();
    assert_eq!(e.file, "modules.softdep");

    // Every prefix of good files gives an answer or an error.
    let soft = "softdep top pre: crc32c post: after\n";
    let requests = [Request::Module("top"), Request::Modalias("usb:v1D6Bp0002d")];
    for (which, full) in [DEP, ALIAS, BUILTIN, soft].into_iter().enumerate() {
        for end in 0..full.len() {
            let mut t = [DEP, ALIAS, BUILTIN, soft];
            t[which] = &full[..end];
            let texts = Texts {
                dep: t[0],
                alias: t[1],
                builtin: t[2],
                builtin_modinfo: b"",
                softdep: t[3],
            };
            let _ = plan(&texts, &requests);
        }
    }
}

#[test]
fn softdep_text() {
    let parsed = parse_softdep(
        "# Soft dependencies extracted from modules themselves.\n\nsoftdep cifs gcm\r\nsoftdep a pre: b c post: d pre: e\n",
    )
    .unwrap();
    assert_eq!(parsed.len(), 2);
    assert_eq!(
        (parsed[0].module, &parsed[0].other[..]),
        ("cifs", &["gcm"][..])
    );
    assert!(parsed[0].pre.is_empty() && parsed[0].post.is_empty());
    assert_eq!(parsed[1].pre, ["b", "c", "e"]);
    assert_eq!(parsed[1].post, ["d"]);
    for bad in ["softdep\n", "alias a b\n", "\nsoftdeps a pre: b\n"] {
        assert!(parse_softdep(bad).is_err(), "{bad:?}");
    }
}

/// `module.tag=value` strings.
fn modinfo(strings: &[&str]) -> Vec<u8> {
    strings
        .iter()
        .flat_map(|s| [s.as_bytes(), b"\0"].concat())
        .collect()
}

fn with_modinfo(file: &[u8], softdep: &str, requests: &[Request<'_>]) -> Result<Plan, PlanError> {
    plan(
        &Texts {
            dep: DEP,
            alias: ALIAS,
            builtin: BUILTIN,
            builtin_modinfo: file,
            softdep,
        },
        requests,
    )
}

fn firmware(p: &Plan) -> Vec<(&str, &str)> {
    p.builtin_firmware
        .iter()
        .map(|f| (f.module.as_str(), f.firmware.as_str()))
        .collect()
}

#[test]
fn plan_builtin_modinfo() {
    let file = modinfo(&[
        "built-in.alias=pci:v0000AAAAd*",
        "built-in.firmware=b/one.bin",
        "built-in.author=not \u{e9} alias",
        "other.firmware=never.bin",
        "built-in.firmware=two.bin",
        "built-in.firmware=b/one.bin",
        "unlisted.alias=fs-thing",
        "unlisted.alias=usb:v1D6B*",
        "unlisted.firmware=u.bin",
        "low-one.firmware=stale.bin",
    ]);
    let p = with_modinfo(&file, "", &[Request::Modalias("pci:v0000AAAAd00000001")]).unwrap();
    assert_eq!(p.builtin, ["built_in"]);
    assert_eq!(p.unknown.len(), 0);
    assert_eq!(names(&p), [] as [&str; 0]);
    // Only what the request matched, each pair once, in file order.
    assert_eq!(
        firmware(&p),
        [("built_in", "b/one.bin"), ("built_in", "two.bin")]
    );

    // `-` and `_` alike; a module `modules.builtin` does not list is built in all the same.
    let p = with_modinfo(&file, "", &[Request::Modalias("fs_thing")]).unwrap();
    assert_eq!(
        (&p.builtin[..], p.unknown.len()),
        (&["unlisted".to_string()][..], 0)
    );
    assert_eq!(firmware(&p), [("unlisted", "u.bin")]);
    let p = with_modinfo(&file, "", &[Request::Module("unlisted")]).unwrap();
    assert_eq!(
        (&p.builtin[..], p.unknown.len()),
        (&["unlisted".to_string()][..], 0)
    );
    assert_eq!(firmware(&p), [("unlisted", "u.bin")]);

    // A string that both a loadable module and a built-in driver serve gives both.
    let p = with_modinfo(&file, "", &[Request::Modalias("usb:v1D6Bp0092d0606")]).unwrap();
    assert_eq!(names(&p), ["after"]);
    assert_eq!(p.builtin, ["unlisted"]);

    // A module of `modules.dep` is loaded by name, whatever stale strings say, and its firmware is not listed here.
    let p = with_modinfo(&file, "", &[Request::Module("low_one")]).unwrap();
    assert_eq!(names(&p), ["low_one"]);
    assert_eq!((p.builtin.len(), p.builtin_firmware.len()), (0, 0));

    // A soft dependency that only a built-in serves is not missing, and its firmware is listed.
    let p = with_modinfo(
        &file,
        "softdep after pre: fs-thing\n",
        &[Request::Module("after")],
    )
    .unwrap();
    assert_eq!(p.softdep_missing.len(), 0);
    assert_eq!(firmware(&p), [("unlisted", "u.bin")]);

    // Without the file, as before.
    let p = with_modinfo(b"", "", &[Request::Modalias("fs_thing")]).unwrap();
    assert_eq!((p.unknown.len(), p.builtin.len()), (1, 0));
}

#[test]
fn plan_builtin_modinfo_hostile() {
    let refused = |file: &[u8]| {
        with_modinfo(file, "", &[Request::Modalias("q")])
            .unwrap_err()
            .file
    };
    for bad in [
        &b"nodot\0"[..],
        b"a.alias=x[\0",
        b"a.alias=\xff\0",
        b"a.firmware=\xff\0",
        b"\xff.license=GPL\0",
        b"a.alias=[[:a:]]\0",
    ] {
        assert_eq!(refused(bad), "modules.builtin.modinfo", "{bad:?}");
    }
    // Other values need not be text.
    assert!(with_modinfo(b"a.author=\xff\0", "", &[]).is_ok());
    let many = b"a.alias=b\0".repeat((1 << 19) + 1);
    assert_eq!(refused(&many), "modules.builtin.modinfo");
    let file = modinfo(&["a.alias=q", "a.firmware=f"]);
    for end in 0..=file.len() {
        let _ = with_modinfo(&file[..end], "", &[Request::Modalias("q")]);
    }
}

#[test]
fn plan_caps() {
    // Patterns whose literal head does not fit cost work too.
    let alias = "alias zz:* a\n".repeat(40_000);
    let queries: Vec<String> = (0..MAX_REQUESTS).map(|i| format!("q{i}")).collect();
    let requests: Vec<_> = queries.iter().map(|q| Request::Modalias(q)).collect();
    let texts = Texts {
        dep: "a.ko:\n",
        alias: &alias,
        builtin: "",
        builtin_modinfo: b"",
        softdep: "",
    };
    let e = plan(&texts, &requests).unwrap_err();
    assert!(e.message.contains("too much pattern matching"), "{e}");

    let soft = format!("softdep a {}\n", "w ".repeat(MAX_SOFT_WORDS));
    let e = run(&soft, &[]).unwrap_err();
    assert_eq!(
        (e.file, e.message.as_str()),
        ("modules.softdep", "too many words")
    );

    let builtin = "a\n".repeat(MAX_BUILTINS + 1);
    let texts = Texts {
        dep: "a.ko:\n",
        alias: "",
        builtin: &builtin,
        builtin_modinfo: b"",
        softdep: "",
    };
    let e = plan(&texts, &[]).unwrap_err();
    assert_eq!(
        (e.file, e.message.as_str()),
        ("modules.builtin", "too many lines")
    );

    // A message that quotes the input stays short, and whole characters.
    let dep = format!("/{}:\n", "\u{e9}".repeat(100_000));
    let texts = Texts {
        dep: &dep,
        alias: "",
        builtin: "",
        builtin_modinfo: b"",
        softdep: "",
    };
    let e = plan(&texts, &[]).unwrap_err();
    assert!(
        e.message.len() < 600 && e.message.ends_with("..."),
        "{}",
        e.message.len()
    );
}
