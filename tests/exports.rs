//! Rows `exports.names`, `exports.crc`, `exports.legacy-crc`, `exports.kflags`, `exports.hostile`.
#![allow(
    unknown_lints,
    clippy::assert_is_empty,
    clippy::cast_possible_truncation,
    clippy::doc_markdown,
    clippy::many_single_char_names
)]
mod common;
use common::*;
use kmodkit::exports::{self, Layout, MAX_NAME, Value};
use kmodkit::{Elf, Error, Exports, Module};

fn read(file: &[u8]) -> Result<Exports<'_>, Error> {
    Module::parse(file).unwrap().exports()
}

fn layout(shape: Shape) -> Layout {
    match shape {
        Shape::Abs2 => Layout::Absolute,
        Shape::Abs3 => Layout::AbsoluteNs,
        Shape::Prel2 => Layout::Prel32,
        Shape::Prel3 => Layout::Prel32Ns,
    }
}

fn sample() -> [Exp; 5] {
    let mut beta = exp("beta", At::Func(16));
    beta.gpl = true;
    beta.ns = "NS_B";
    let mut delta = exp("delta", At::Abs(0x1234));
    delta.gpl = true;
    [
        exp("alpha", At::Text(8)),
        beta,
        exp("gamma", At::Text(40)),
        delta,
        exp("epsilon", At::Undef),
    ]
}

#[test]
fn exports_names() {
    for (f, machine) in EXPORT_TARGETS {
        for shape in SHAPES {
            let ctx = (machine, f.big, shape);
            let file = ko(f, machine, shape, false, &sample()).file(f);
            let elf = Elf::parse(&file).unwrap();
            let text = elf
                .sections()
                .iter()
                .position(|h| elf.section_name(h).unwrap() == b".text")
                .unwrap();
            let x = read(&file).unwrap();
            assert_eq!(x.layout, Some(layout(shape)), "{ctx:?}");
            assert!(!x.ignored_gpl_tables);
            // table order: __ksymtab, then __ksymtab_gpl
            let names: Vec<&[u8]> = x.entries.iter().map(|e| e.name).collect();
            assert_eq!(
                names,
                [&b"alpha"[..], b"gamma", b"epsilon", b"beta", b"delta"],
                "{ctx:?}"
            );
            let at = |offset| Value::Section {
                index: text,
                offset,
            };
            let get = |n: &str| x.get(n.as_bytes()).unwrap();
            assert_eq!(get("alpha").value, at(8), "{ctx:?}");
            assert_eq!(get("beta").value, at(16));
            assert_eq!(get("gamma").value, at(40));
            assert_eq!(get("delta").value, Value::Absolute(0x1234));
            assert_eq!(get("epsilon").value, Value::Undefined(b"epsilon"));
            let ns = if shape.fields() == 3 {
                Some(&b"NS_B"[..])
            } else {
                None
            };
            assert_eq!(get("beta").namespace, ns, "{ctx:?}");
            assert_eq!(get("alpha").namespace, None);
            for e in &x.entries {
                assert_eq!(e.gpl_only, e.name == b"beta" || e.name == b"delta");
                assert_eq!(e.crc, None);
            }
            assert!(x.get(b"alph").is_none());
        }
        // Before v6.5 a symbol without a namespace has the literal 0 and no relocation.
        for shape in [Shape::Abs3, Shape::Prel3] {
            let list = [exp("a", At::Text(0)), exp("b", At::Text(4))];
            let mut o = ko(f, machine, shape, false, &list);
            let w = shape.word();
            o.rela("__ksymtab")
                .retain(|r| r.offset % (3 * w) as u64 != 2 * w as u64);
            for entry in o.data("__ksymtab").chunks_mut(3 * w) {
                entry[2 * w..].fill(0);
            }
            let file = o.file(f);
            let x = read(&file).unwrap();
            assert_eq!(x.layout, Some(layout(shape)));
            assert_eq!(x.entries.len(), 2);
            assert!(x.entries.iter().all(|e| e.namespace.is_none()));
            // a namespace word that is neither relocated nor zero
            o.data("__ksymtab")[2 * w] = 1;
            assert_eq!(
                read(&o.file(f)).unwrap_err(),
                Error::Invalid("export table fits no kernel_symbol layout")
            );
        }
    }
    // Nothing exported: no tables, no entries, whatever the machine.
    for f in ALL {
        let file = module_file(f);
        let x = read(&file).unwrap();
        assert!(x.entries.is_empty() && x.layout.is_none());
    }
    // Tables on a machine, class or byte order that is not read.
    let unsupported =
        Error::Unsupported("exports of a module for this machine, class or byte order");
    for (big, machine) in [(false, 40), (true, X86_64)] {
        let f = if big { ALL[1] } else { ALL[0] };
        let o = ko(f, machine, Shape::Prel3, false, &[exp("a", At::Text(0))]);
        assert_eq!(read(&o.file(f)).unwrap_err(), unsupported, "{machine}");
    }
    let file = build_elf_for(ALL[2], 1, AARCH64, &[sec("__ksymtab", vec![0; 12])]);
    assert_eq!(read(&file).unwrap_err(), unsupported);
    // Only a relocatable object.
    let file = build_elf(ALL[0], 2, &[]);
    assert_eq!(
        exports::read(&Elf::parse(&file).unwrap()).unwrap_err(),
        Error::Invalid("not a relocatable object (ET_REL)")
    );
}

fn with_crcs(crc: fn(u32) -> Crc) -> [Exp; 3] {
    let mut a = exp("alpha", At::Text(0));
    let mut b = exp("beta", At::Text(4));
    let mut c = exp("gamma", At::Text(8));
    a.crc = crc(0x1122_3344);
    b.crc = crc(0xdead_beef);
    b.gpl = true;
    c.crc = crc(0x0000_0001);
    [a, b, c]
}

fn crcs_of(x: &Exports<'_>) -> Vec<(Vec<u8>, Option<u32>)> {
    x.entries.iter().map(|e| (e.name.to_vec(), e.crc)).collect()
}

fn expected() -> Vec<(Vec<u8>, Option<u32>)> {
    vec![
        (b"alpha".to_vec(), Some(0x1122_3344)),
        (b"gamma".to_vec(), Some(1)),
        (b"beta".to_vec(), Some(0xdead_beef)),
    ]
}

#[test]
fn exports_crc() {
    let pair = Error::Invalid("__kcrctab does not pair with __ksymtab");
    for (f, machine) in EXPORT_TARGETS {
        for shape in SHAPES {
            let file = ko(f, machine, shape, false, &with_crcs(Crc::Literal)).file(f);
            assert_eq!(
                crcs_of(&read(&file).unwrap()),
                expected(),
                "{machine} {}",
                f.big
            );
        }
        // one word short, one word long
        let mut o = ko(f, machine, Shape::Prel3, false, &with_crcs(Crc::Literal));
        o.data("__kcrctab").truncate(4);
        assert_eq!(read(&o.file(f)).unwrap_err(), pair);
        o.data("__kcrctab").resize(12, 0);
        assert_eq!(read(&o.file(f)).unwrap_err(), pair);
        // CRCs with no table of names
        let mut o = ko(f, machine, Shape::Prel3, false, &[]);
        o.secs.push(("__kcrctab", vec![0; 4]));
        assert_eq!(read(&o.file(f)).unwrap_err(), pair);
    }
}

#[test]
fn exports_legacy_crc() {
    for (f, machine) in EXPORT_TARGETS {
        let file = ko(f, machine, Shape::Prel3, false, &with_crcs(Crc::Symbol)).file(f);
        assert_eq!(crcs_of(&read(&file).unwrap()), expected(), "{machine}");

        let one = |crc| {
            let mut a = exp("alpha", At::Text(0));
            a.crc = crc;
            ko(f, machine, Shape::Prel3, false, &[a])
        };
        // S + A
        let mut o = one(Crc::Symbol(0x100));
        o.rela("__kcrctab")[0].addend = 5;
        assert_eq!(read(&o.file(f)).unwrap().entries[0].crc, Some(0x105));
        // genksyms made none
        let o = one(Crc::Weak);
        assert_eq!(read(&o.file(f)).unwrap().entries[0].crc, None);

        let refuse = |o: &Obj, want: Error| assert_eq!(read(&o.file(f)).unwrap_err(), want);
        let crc_symbol = |o: &Obj| o.rela_ref("__kcrctab")[0].sym as usize - 1;
        let mut o = one(Crc::Weak);
        let s = crc_symbol(&o);
        o.syms[s].info = 0x10;
        refuse(&o, Error::Invalid("CRC symbol is undefined"));
        let mut o = one(Crc::Symbol(0xffff_ffff));
        o.rela("__kcrctab")[0].addend = 1;
        refuse(&o, Error::Invalid("CRC wider than 32 bits"));
        let mut o = one(Crc::Symbol(7));
        let s = crc_symbol(&o);
        o.syms[s].shn = Shn::Sec(".text");
        refuse(&o, Error::Unsupported("CRC relocation against a section"));
        let mut o = one(Crc::Symbol(7));
        o.rela("__kcrctab")[0].kind = pc32(machine);
        refuse(&o, Error::Unsupported("relocation type in __kcrctab"));
        for offset in [2, 4] {
            let mut o = one(Crc::Symbol(7));
            o.rela("__kcrctab")[0].offset = offset;
            refuse(&o, Error::Invalid("relocation off a word of __kcrctab"));
        }
    }
}

#[test]
fn exports_kflags() {
    for (f, machine) in EXPORT_TARGETS {
        let mut list = sample();
        list[0].crc = Crc::Literal(0xaaaa_0001);
        let file = ko(f, machine, Shape::Prel3, true, &list).file(f);
        let x = read(&file).unwrap();
        let got: Vec<(&[u8], bool)> = x.entries.iter().map(|e| (e.name, e.gpl_only)).collect();
        assert_eq!(
            got,
            [
                (&b"alpha"[..], false),
                (b"beta", true),
                (b"gamma", false),
                (b"delta", true),
                (b"epsilon", false)
            ]
        );
        assert_eq!(x.entries[0].crc, Some(0xaaaa_0001));
        assert!(!x.ignored_gpl_tables);
        // only bit 0 is KSYM_FLAG_GPL_ONLY
        let mut o = ko(f, machine, Shape::Prel3, true, &list);
        o.data("__kflagstab").copy_from_slice(&[2, 3, 0xfe, 1, 0]);
        let gpl: Vec<bool> = read(&o.file(f))
            .unwrap()
            .entries
            .iter()
            .map(|e| e.gpl_only)
            .collect();
        assert_eq!(gpl, [false, true, false, true, false]);
        // a _gpl table beside __kflagstab is ignored, as a v7.1 loader does
        o.secs.push(("__ksymtab_gpl", vec![0; 12]));
        let file = o.file(f);
        let x = read(&file).unwrap();
        assert!(x.ignored_gpl_tables);
        assert_eq!(x.entries.len(), 5);
        // one flag byte per entry
        let pair = Error::Invalid("__kflagstab does not pair with __ksymtab");
        for n in [4, 6] {
            let mut o = ko(f, machine, Shape::Prel3, true, &list);
            o.data("__kflagstab").resize(n, 0);
            assert_eq!(read(&o.file(f)).unwrap_err(), pair);
        }
    }
}

fn two(f: Fmt, machine: u16) -> Obj {
    let list = [exp("alpha", At::Text(0)), exp("beta", At::Text(4))];
    ko(f, machine, Shape::Prel3, false, &list)
}

fn refused(o: &Obj, f: Fmt, want: Error) {
    assert_eq!(read(&o.file(f)).unwrap_err(), want);
}

#[test]
fn exports_relocations() {
    for (f, machine) in EXPORT_TARGETS {
        // NONE relocations do nothing: 0, and on AArch64 the withdrawn 256.
        let mut o = two(f, machine);
        let none = Rela {
            offset: 0,
            sym: 0,
            kind: 0,
            addend: 0,
        };
        o.rela("__ksymtab").push(none);
        if machine == AARCH64 {
            o.rela("__ksymtab").push(Rela { kind: 256, ..none });
        }
        assert_eq!(read(&o.file(f)).unwrap().entries.len(), 2);

        // another type, alone or mixed in
        let other = Error::Unsupported("relocation type in an export table");
        let mut o = two(f, machine);
        for r in o.rela("__ksymtab") {
            r.kind = if machine == X86_64 { 4 } else { 260 };
        }
        refused(&o, f, other);
        let mut o = two(f, machine);
        o.rela("__ksymtab")[3].kind = abs64(machine);
        refused(
            &o,
            f,
            Error::Unsupported("mixed relocation types in an export table"),
        );
        // the numbers belong to one machine
        if !f.big {
            let mut o = two(f, machine);
            o.machine = if machine == X86_64 { AARCH64 } else { X86_64 };
            refused(&o, f, other);
        }

        let bare = Error::Invalid("export table without relocations");
        let mut o = two(f, machine);
        o.relas.clear();
        refused(&o, f, bare);
        let mut o = two(f, machine);
        o.rela("__ksymtab").clear();
        refused(&o, f, bare);
        let mut o = two(f, machine);
        let first = o.rela("__ksymtab")[0];
        o.rela("__ksymtab").push(first);
        refused(&o, f, Error::Invalid("two relocations for one place"));
        let mut o = two(f, machine);
        o.relas.push(("__ksymtab", Vec::new()));
        refused(
            &o,
            f,
            Error::Invalid("two relocation sections for one section"),
        );
        for offset in [1, 24, u64::MAX - 3] {
            let mut o = two(f, machine);
            o.rela("__ksymtab")[0].offset = offset;
            refused(
                &o,
                f,
                Error::Invalid("relocation off a field of the export table"),
            );
        }

        // the section headers
        let o = two(f, machine);
        let patch = |name: &str, change: fn(&mut Sec), want: Error| {
            let mut secs = o.sections(f);
            change(secs.iter_mut().find(|s| s.name == name).unwrap());
            let file = build_elf_for(f, 1, machine, &secs);
            assert_eq!(read(&file).unwrap_err(), want);
        };
        patch(
            ".rela__ksymtab",
            |s| s.kind = 9,
            Error::Unsupported("SHT_REL relocations"),
        );
        patch(
            ".rela__ksymtab",
            |s| s.data.push(0),
            Error::Invalid("relocation section size"),
        );
        patch(
            ".rela__ksymtab",
            |s| s.link = 1,
            Error::Invalid("relocation section does not link to a symbol table"),
        );
        patch(
            ".symtab",
            |s| s.link = 999,
            Error::Invalid("symbol table without a string table"),
        );
        patch(
            ".symtab",
            |s| s.data.truncate(24),
            Error::Truncated("symbol table entry"),
        );
    }
}

#[test]
fn exports_symbols() {
    for (f, machine) in EXPORT_TARGETS {
        let value_symbol = |o: &mut Obj| {
            let s = o.sym("v", 0x12, Shn::Sec(".text"), 0);
            o.rela("__ksymtab")[0].sym = s;
            s as usize - 1
        };
        let mut o = two(f, machine);
        o.rela("__ksymtab")[0].sym = 0xffff;
        refused(&o, f, Error::Truncated("symbol table entry"));
        let mut o = two(f, machine);
        let s = value_symbol(&mut o);
        o.syms[s].shn = Shn::Raw(200);
        refused(&o, f, Error::Invalid("symbol section index"));
        o.syms[s].shn = Shn::Raw(0xfff2);
        refused(
            &o,
            f,
            Error::Unsupported("symbol in a reserved section index"),
        );
        // STN_UNDEF: the symbol value is 0
        let mut o = two(f, machine);
        o.rela("__ksymtab")[0].sym = 0;
        o.rela("__ksymtab")[0].addend = 77;
        let file = o.file(f);
        assert_eq!(read(&file).unwrap().entries[0].value, Value::Absolute(77));
        // an absolute symbol: S + A as well
        let mut o = two(f, machine);
        let s = value_symbol(&mut o);
        (o.syms[s].shn, o.syms[s].value) = (Shn::Abs, 100);
        o.rela("__ksymtab")[0].addend = 5;
        let file = o.file(f);
        assert_eq!(read(&file).unwrap().entries[0].value, Value::Absolute(105));
        // the extended section index
        let mut o = two(f, machine);
        let s = value_symbol(&mut o);
        o.syms[s].shn = Shn::Extended(".text");
        let file = o.file(f);
        assert_eq!(
            read(&file).unwrap().entries[0].value,
            Value::Section {
                index: 1,
                offset: 0
            }
        );
        let mut secs = o.sections(f);
        secs.retain(|s| s.name != ".symtab_shndx");
        assert_eq!(
            read(&build_elf_for(f, 1, machine, &secs)).unwrap_err(),
            Error::Invalid("SHN_XINDEX without SHT_SYMTAB_SHNDX")
        );
        // targets
        let outside = Error::Invalid("relocation target outside its section");
        for addend in [-1, 257] {
            let mut o = two(f, machine);
            o.rela("__ksymtab")[0].addend = addend;
            refused(&o, f, outside);
        }
        let fits = Error::Invalid("export table fits no kernel_symbol layout");
        // a name that does not point into __ksymtab_strings
        let mut o = two(f, machine);
        o.rela("__ksymtab")[1].sym = 1;
        refused(&o, f, fits);
        // a value that does
        let mut o = two(f, machine);
        o.rela("__ksymtab")[0] = Rela {
            offset: 0,
            sym: 2,
            kind: pc32(machine),
            addend: 0,
        };
        refused(&o, f, fits);
        // a missing value
        let mut o = two(f, machine);
        o.rela("__ksymtab").remove(0);
        refused(&o, f, fits);
        // part of an entry more
        let mut o = two(f, machine);
        o.data("__ksymtab").extend_from_slice(&[0; 4]);
        refused(&o, f, fits);
    }
}

#[test]
fn exports_tables() {
    for (f, machine) in EXPORT_TARGETS {
        // names: every name by the section symbol of the strings, the offset as the addend
        let name = |strings: &[u8], offset: i64| {
            let mut o = two(f, machine);
            *o.data("__ksymtab_strings") = strings.to_vec();
            for (i, r) in o.rela("__ksymtab").iter_mut().enumerate() {
                if i % 3 != 0 {
                    r.sym = 2;
                    r.addend = if i % 3 == 1 { offset } else { 0 };
                }
            }
            o
        };
        refused(&name(b"\0x\0", 0), f, Error::Invalid("empty export name"));
        refused(
            &name(b"\0abc", 1),
            f,
            Error::Invalid("unterminated export name"),
        );
        let mut long = vec![0];
        long.extend(std::iter::repeat_n(b'n', MAX_NAME));
        long.push(0);
        let file = name(&long, 1).file(f);
        assert_eq!(read(&file).unwrap().entries[0].name.len(), MAX_NAME);
        long.insert(1, b'n');
        refused(&name(&long, 1), f, Error::TooLarge("export name"));

        // two tables of one name, two shapes, and the tables dropped by v5.12
        let mut o = two(f, machine);
        o.secs.push(("__ksymtab", vec![0; 12]));
        refused(
            &o,
            f,
            Error::Invalid("more than one export table of a name"),
        );
        let mut beta = exp("beta", At::Text(4));
        beta.gpl = true;
        let list = [exp("alpha", At::Text(0)), beta];
        let mut o = ko(f, machine, Shape::Prel3, false, &list);
        o.data("__ksymtab_gpl").truncate(8);
        o.rela("__ksymtab_gpl").truncate(2);
        refused(&o, f, Error::Invalid("export tables of different layouts"));
        for table in [
            "__ksymtab_unused",
            "__ksymtab_unused_gpl",
            "__ksymtab_gpl_future",
        ] {
            let mut o = two(f, machine);
            o.secs.push((table, vec![0; 12]));
            refused(
                &o,
                f,
                Error::Unsupported("unused or gpl_future export tables"),
            );
        }
    }
}

/// Runs `work` on its own thread and fails instead of hanging when it does not finish.
fn within(seconds: u64, work: fn()) {
    let (done, wait) = std::sync::mpsc::channel();
    let t = std::thread::spawn(move || {
        work();
        let _ = done.send(());
    });
    let timed_out = wait.recv_timeout(std::time::Duration::from_secs(seconds))
        == Err(std::sync::mpsc::RecvTimeoutError::Timeout);
    assert!(!timed_out, "did not finish in {seconds} s");
    t.join().unwrap();
}

fn copy(secs: &[Sec]) -> Vec<Sec> {
    secs.iter()
        .map(|s| {
            let mut c = sec(&s.name, s.data.clone());
            (c.kind, c.link, c.info) = (s.kind, s.link, s.info);
            c
        })
        .collect()
}

fn mutate_everything() {
    let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut rnd = move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    let touch = |file: &[u8]| {
        if let Ok(m) = Module::parse(file) {
            let _ = m.exports();
        }
    };
    for (f, machine) in EXPORT_TARGETS {
        for (shape, flags) in [
            (Shape::Prel3, false),
            (Shape::Prel3, true),
            (Shape::Abs2, false),
        ] {
            let mut list = sample();
            list[0].crc = Crc::Literal(1);
            list[1].crc = Crc::Symbol(2);
            list[3].crc = Crc::Weak;
            let o = ko(f, machine, shape, flags, &list);
            let base = o.file(f);
            assert!(read(&base).is_ok());
            for n in 0..base.len() {
                touch(&base[..n]);
            }
            // every byte set to the extremes
            for i in 0..base.len() {
                for v in [0, 1, 0x7f, 0xff] {
                    let mut m = base.clone();
                    m[i] = v;
                    touch(&m);
                }
            }
            for _ in 0..3000 {
                let mut m = base.clone();
                for _ in 0..=(rnd() % 6) {
                    let i = (rnd() as usize) % m.len();
                    m[i] = (rnd() & 0xff) as u8;
                }
                touch(&m);
            }
            // whole sections cut, doubled or re-linked
            let secs = o.sections(f);
            for _ in 0..1500 {
                let mut s = copy(&secs);
                let i = (rnd() as usize) % s.len();
                match rnd() % 4 {
                    0 => {
                        let n = (rnd() as usize) % (s[i].data.len() + 1);
                        s[i].data.truncate(n);
                    }
                    1 => {
                        let again = s[i].data.clone();
                        s[i].data.extend_from_slice(&again);
                    }
                    2 => s[i].link = (rnd() % 20) as u32,
                    _ => s[i].info = (rnd() % 20) as u32,
                }
                touch(&build_elf_for(f, 1, machine, &s));
            }
        }
    }
}

#[test]
fn exports_hostile() {
    within(120, mutate_everything);
}

/// Hundreds of thousands of relocations aimed at one long string are refused by a work cap, not scanned one by one.
#[test]
fn exports_string_work_cap() {
    assert_eq!(
        read(&one_string(40_000)).unwrap_err(),
        Error::TooLarge("export string work")
    );
}

/// A 969 KB file whose 16,000 exports shared one 4,096-byte name took `kmodkit info` 3.2 s and 325 MB: the cap also bounds
/// what the printed names can add up to.
#[test]
fn exports_shared_name_output_cap() {
    let file = one_string(3_000);
    assert!(file.len() < 1 << 20);
    assert_eq!(
        read(&file).unwrap_err(),
        Error::TooLarge("export string work")
    );
    let small = one_string(100);
    assert_eq!(read(&small).unwrap().entries.len(), 100);
}

/// An undefined value symbol's name is scanned once per export, so it counts against the cap too.
#[test]
fn exports_undefined_value_name_is_counted() {
    let long = "u".repeat(4_000);
    let f = ALL[0];
    let entries = 3_000_usize;
    let mut o = Obj {
        machine: 62,
        secs: vec![
            ("__ksymtab", vec![0; 12 * entries]),
            ("__ksymtab_strings", b"a\0".to_vec()),
        ],
        relas: vec![("__ksymtab", Vec::new())],
        syms: Vec::new(),
    };
    let strings = o.sym("", 3, Shn::Sec("__ksymtab_strings"), 0);
    let undefined = o.sym(&long, 1, Shn::Undef, 0);
    for i in 0..entries as u64 {
        for field in 0..3 {
            o.rela("__ksymtab").push(Rela {
                offset: 12 * i + 4 * field,
                sym: if field == 0 { undefined } else { strings },
                kind: 2,
                addend: 0,
            });
        }
    }
    assert_eq!(
        read(&o.file(f)).unwrap_err(),
        Error::TooLarge("export string work")
    );
}

/// A module of `entries` exports whose name and namespace fields all point at one 4,000-byte string.
fn one_string(entries: usize) -> Vec<u8> {
    let f = ALL[0];
    let mut o = Obj {
        machine: 62,
        secs: vec![
            ("__ksymtab", vec![0; 12 * entries]),
            ("__data", vec![0; 4]),
            ("__ksymtab_strings", [vec![b'a'; 4000], vec![0]].concat()),
        ],
        relas: vec![("__ksymtab", Vec::new())],
        syms: Vec::new(),
    };
    let strings = o.sym("", 3, Shn::Sec("__ksymtab_strings"), 0);
    let data = o.sym("v", 1, Shn::Sec("__data"), 0);
    for i in 0..entries as u64 {
        for field in 0..3 {
            o.rela("__ksymtab").push(Rela {
                offset: 12 * i + 4 * field,
                sym: if field == 0 { data } else { strings },
                kind: 2,
                addend: 0,
            });
        }
    }
    o.file(f)
}

/// Name lengths at the cap, for a string left unterminated and for the name of an undefined symbol.
#[test]
fn exports_name_cap_edges() {
    for (f, machine) in EXPORT_TARGETS {
        // MAX_NAME bytes that end the section: unterminated, not too long
        let mut o = two(f, machine);
        let mut strings = vec![0];
        strings.extend(std::iter::repeat_n(b'n', MAX_NAME));
        *o.data("__ksymtab_strings") = strings;
        for (i, r) in o.rela("__ksymtab").iter_mut().enumerate() {
            if i % 3 != 0 {
                r.sym = 2;
                r.addend = i64::from(i % 3 == 1);
            }
        }
        refused(&o, f, Error::Invalid("unterminated export name"));

        let undefined = |len: usize| {
            let mut o = two(f, machine);
            let s = o.sym(&"u".repeat(len), 0x10, Shn::Undef, 0);
            o.rela("__ksymtab")[0].sym = s;
            o
        };
        let file = undefined(MAX_NAME).file(f);
        let x = read(&file).unwrap();
        assert!(
            matches!(x.entries.first().unwrap().value, Value::Undefined(n) if n.len() == MAX_NAME)
        );
        refused(&undefined(MAX_NAME + 1), f, Error::TooLarge("symbol name"));
    }
}

/// More relocations for `__kcrctab` than there can be exports are refused before they are collected.
#[test]
fn exports_relocation_count_cap() {
    let f = ALL[0];
    let mut o = two(f, X86_64);
    o.secs.push(("__kcrctab", vec![0; 8]));
    let r = Rela {
        offset: 0,
        sym: 0,
        kind: abs32(X86_64),
        addend: 0,
    };
    o.relas.push(("__kcrctab", vec![r; (1 << 20) + 1]));
    refused(&o, f, Error::TooLarge("relocation count"));
}
