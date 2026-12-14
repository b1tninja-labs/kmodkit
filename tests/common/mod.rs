//! Test-only emitters. They write bytes from the layouts in `docs/facts-modules.md` and the gABI offsets of
//! `elfreader`'s fact E2, and share no code with the crate's parsers.
#![allow(dead_code)]

pub const MARKER: &[u8] = b"~Module signature appended~\n";

#[derive(Clone, Copy)]
pub struct Fmt {
    pub elf32: bool,
    pub big: bool,
}

pub const ALL: [Fmt; 4] = [
    Fmt {
        elf32: false,
        big: false,
    },
    Fmt {
        elf32: false,
        big: true,
    },
    Fmt {
        elf32: true,
        big: false,
    },
    Fmt {
        elf32: true,
        big: true,
    },
];

impl Fmt {
    pub fn w16(self, v: &mut Vec<u8>, x: u16) {
        v.extend_from_slice(&if self.big {
            x.to_be_bytes()
        } else {
            x.to_le_bytes()
        });
    }
    pub fn w32(self, v: &mut Vec<u8>, x: u32) {
        v.extend_from_slice(&if self.big {
            x.to_be_bytes()
        } else {
            x.to_le_bytes()
        });
    }
    pub fn w64(self, v: &mut Vec<u8>, x: u64) {
        v.extend_from_slice(&if self.big {
            x.to_be_bytes()
        } else {
            x.to_le_bytes()
        });
    }
    /// An address-sized field (`Elf_Addr`/`Elf_Off`): 4 bytes for ELF32, 8 for ELF64.
    pub fn wword(self, v: &mut Vec<u8>, x: u64) {
        if self.elf32 {
            self.w32(v, u32::try_from(x).unwrap());
        } else {
            self.w64(v, x);
        }
    }
    pub fn word(self) -> usize {
        if self.elf32 { 4 } else { 8 }
    }
}

pub struct Sec {
    pub name: String,
    pub kind: u32,
    pub data: Vec<u8>,
    pub link: u32,
    pub info: u32,
    pub flags: u64,
}

pub fn sec(name: &str, data: Vec<u8>) -> Sec {
    Sec {
        name: name.to_string(),
        kind: 1,
        data,
        link: 0,
        info: 0,
        flags: 2, // SHF_ALLOC, as in a linked module
    }
}

/// An ET_REL (or other `etype`) file: header, section bodies, `.shstrtab`, then the section header table.
pub fn build_elf(f: Fmt, etype: u16, secs: &[Sec]) -> Vec<u8> {
    build_elf_for(f, etype, if f.elf32 { 3 } else { 62 }, secs)
}

/// [`build_elf`] with a chosen `e_machine`.
pub fn build_elf_for(f: Fmt, etype: u16, machine: u16, secs: &[Sec]) -> Vec<u8> {
    let ehsize = if f.elf32 { 52 } else { 64 };
    let shentsize: u16 = if f.elf32 { 40 } else { 64 };
    // names
    let mut shstr = vec![0u8];
    let mut name_off = vec![0u32];
    for s in secs {
        name_off.push(shstr.len() as u32);
        shstr.extend_from_slice(s.name.as_bytes());
        shstr.push(0);
    }
    let strtab_name = shstr.len() as u32;
    shstr.extend_from_slice(b".shstrtab\0");
    // bodies
    let mut body = Vec::new();
    let mut offs = vec![0u64];
    for s in secs {
        offs.push((ehsize + body.len()) as u64);
        if s.kind != 8 {
            body.extend_from_slice(&s.data);
        }
    }
    let str_off = (ehsize + body.len()) as u64;
    body.extend_from_slice(&shstr);
    let shoff = (ehsize + body.len()) as u64;
    let shnum = secs.len() as u16 + 2;
    let mut v = Vec::new();
    v.extend_from_slice(&[
        0x7f,
        b'E',
        b'L',
        b'F',
        if f.elf32 { 1 } else { 2 },
        if f.big { 2 } else { 1 },
        1,
        0,
    ]);
    v.extend_from_slice(&[0; 8]);
    f.w16(&mut v, etype);
    f.w16(&mut v, machine);
    f.w32(&mut v, 1);
    f.wword(&mut v, 0); // entry
    f.wword(&mut v, 0); // phoff
    f.wword(&mut v, shoff);
    f.w32(&mut v, 0); // flags
    f.w16(&mut v, ehsize as u16);
    f.w16(&mut v, 0); // phentsize
    f.w16(&mut v, 0); // phnum
    f.w16(&mut v, shentsize);
    f.w16(&mut v, shnum);
    f.w16(&mut v, shnum - 1);
    assert_eq!(v.len(), ehsize);
    v.extend_from_slice(&body);
    let hdr =
        |v: &mut Vec<u8>, name: u32, kind: u32, off: u64, size: u64, li: (u32, u32), flags: u64| {
            f.w32(v, name);
            f.w32(v, kind);
            f.wword(v, flags); // flags
            f.wword(v, 0); // addr
            f.wword(v, off);
            f.wword(v, size);
            f.w32(v, li.0); // link
            f.w32(v, li.1); // info
            f.wword(v, 1); // addralign
            f.wword(v, 0); // entsize
        };
    hdr(&mut v, 0, 0, 0, 0, (0, 0), 0);
    for (i, s) in secs.iter().enumerate() {
        hdr(
            &mut v,
            name_off[i + 1],
            s.kind,
            offs[i + 1],
            s.data.len() as u64,
            (s.link, s.info),
            s.flags,
        );
    }
    hdr(
        &mut v,
        strtab_name,
        3,
        str_off,
        shstr.len() as u64,
        (0, 0),
        0,
    );
    v
}

/// `.modinfo` bytes: each `tag=value` NUL-terminated, `pad` extra NULs after each.
pub fn modinfo(pairs: &[(&str, &str)], pad: usize) -> Vec<u8> {
    let mut v = Vec::new();
    for (k, val) in pairs {
        v.extend_from_slice(k.as_bytes());
        v.push(b'=');
        v.extend_from_slice(val.as_bytes());
        v.push(0);
        v.extend(std::iter::repeat_n(0u8, pad));
    }
    v
}

/// `__versions` bytes: a `crc` word then a name field filling the 64-byte entry.
pub fn versions(f: Fmt, entries: &[(u64, &str)]) -> Vec<u8> {
    let mut v = Vec::new();
    for (crc, name) in entries {
        let start = v.len();
        f.wword(&mut v, *crc);
        let room = 64 - f.word();
        assert!(name.len() < room, "name must leave room for the NUL");
        v.extend_from_slice(name.as_bytes());
        v.resize(start + 64, 0);
    }
    v
}

pub fn ext_crcs(f: Fmt, crcs: &[u32]) -> Vec<u8> {
    let mut v = Vec::new();
    for c in crcs {
        f.w32(&mut v, *c);
    }
    v
}

pub fn ext_names(names: &[&str]) -> Vec<u8> {
    let mut v = Vec::new();
    for n in names {
        v.extend_from_slice(n.as_bytes());
        v.push(0);
    }
    v
}

/// Appends `[signature][info block][marker]` with the stated fields; `sig_len` is written big-endian whatever the ELF is.
pub fn sign(
    mut file: Vec<u8>,
    sig: &[u8],
    id_type: u8,
    params: [u8; 5],
    pad: [u8; 3],
    sig_len: u32,
) -> Vec<u8> {
    file.extend_from_slice(sig);
    file.extend_from_slice(&[params[0], params[1], id_type, params[3], params[4]]);
    file.extend_from_slice(&pad);
    file.extend_from_slice(&sig_len.to_be_bytes());
    file.extend_from_slice(MARKER);
    file
}

pub fn sign_pkcs7(file: Vec<u8>, sig: &[u8]) -> Vec<u8> {
    let n = sig.len() as u32;
    sign(file, sig, 2, [0; 5], [0; 3], n)
}

/// A complete module: modinfo, versions, this_module.
pub fn module_file(f: Fmt) -> Vec<u8> {
    build_elf(
        f,
        1,
        &[
            sec(
                ".modinfo",
                modinfo(
                    &[
                        ("license", "GPL"),
                        ("depends", "a,b"),
                        ("vermagic", "6.12.0 SMP mod_unload"),
                    ],
                    0,
                ),
            ),
            sec(
                "__versions",
                versions(
                    f,
                    &[(0x1234_5678, "printk"), (0xdead_beef, "module_layout")],
                ),
            ),
            sec(".gnu.linkonce.this_module", vec![0; 64]),
        ],
    )
}

// Export tables. The entry shapes and section names are those of `docs/facts-modules.md` §5, the symbol and
// relocation entries the gABI's `Elf64_Sym` and `Elf64_Rela`, the relocation numbers the psABI tables cited in
// `docs/sources.md`.

pub const X86_64: u16 = 62;
pub const AARCH64: u16 = 183;

/// The three machine and byte order pairs whose exports are read.
pub const EXPORT_TARGETS: [(Fmt, u16); 3] =
    [(ALL[0], X86_64), (ALL[0], AARCH64), (ALL[1], AARCH64)];

pub fn abs64(machine: u16) -> u32 {
    if machine == X86_64 { 1 } else { 257 }
}
pub fn abs32(machine: u16) -> u32 {
    if machine == X86_64 { 10 } else { 258 }
}
pub fn pc32(machine: u16) -> u32 {
    if machine == X86_64 { 2 } else { 261 }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shape {
    Abs2,
    Abs3,
    Prel2,
    Prel3,
}

pub const SHAPES: [Shape; 4] = [Shape::Abs2, Shape::Abs3, Shape::Prel2, Shape::Prel3];

impl Shape {
    pub fn word(self) -> usize {
        if matches!(self, Self::Abs2 | Self::Abs3) {
            8
        } else {
            4
        }
    }
    pub fn fields(self) -> usize {
        if matches!(self, Self::Abs3 | Self::Prel3) {
            3
        } else {
            2
        }
    }
}

#[derive(Clone, Copy)]
pub enum Crc {
    None,
    /// v6.4 on: the number is in the section.
    Literal(u32),
    /// Before v6.4: a relocation against an absolute `__crc_<name>`.
    Symbol(u32),
    /// Before v6.4 when genksyms made none: the weak reference stays undefined.
    Weak,
}

#[derive(Clone, Copy)]
pub enum At {
    /// The `.text` section symbol plus an addend.
    Text(u64),
    /// A symbol of the exported name at this offset of `.text`.
    Func(u64),
    Abs(u64),
    Undef,
}

#[derive(Clone, Copy)]
pub struct Exp {
    pub name: &'static str,
    pub ns: &'static str,
    pub gpl: bool,
    pub crc: Crc,
    pub at: At,
}

pub fn exp(name: &'static str, at: At) -> Exp {
    Exp {
        name,
        ns: "",
        gpl: false,
        crc: Crc::None,
        at,
    }
}

#[derive(Clone)]
pub enum Shn {
    Undef,
    Abs,
    /// The index of the section of this name.
    Sec(&'static str),
    /// `SHN_XINDEX`, the real index in `SHT_SYMTAB_SHNDX`.
    Extended(&'static str),
    Raw(u16),
}

#[derive(Clone)]
pub struct Sym {
    pub name: String,
    pub info: u8,
    pub shn: Shn,
    pub value: u64,
}

#[derive(Clone, Copy)]
pub struct Rela {
    pub offset: u64,
    /// Index into `Obj::syms` plus one: index 0 is the reserved entry.
    pub sym: u32,
    pub kind: u32,
    pub addend: i64,
}

/// A relocatable object before it is serialised, so a test can break one thing.
pub struct Obj {
    pub machine: u16,
    pub secs: Vec<(&'static str, Vec<u8>)>,
    pub relas: Vec<(&'static str, Vec<Rela>)>,
    pub syms: Vec<Sym>,
}

impl Obj {
    pub fn sym(&mut self, name: &str, info: u8, shn: Shn, value: u64) -> u32 {
        self.syms.push(Sym {
            name: name.to_string(),
            info,
            shn,
            value,
        });
        self.syms.len() as u32
    }

    pub fn data(&mut self, name: &str) -> &mut Vec<u8> {
        &mut self.secs.iter_mut().find(|s| s.0 == name).unwrap().1
    }

    pub fn rela_ref(&self, name: &str) -> &[Rela] {
        &self.relas.iter().find(|s| s.0 == name).unwrap().1
    }

    pub fn rela(&mut self, name: &str) -> &mut Vec<Rela> {
        &mut self.relas.iter_mut().find(|s| s.0 == name).unwrap().1
    }

    /// Section indices: the content sections from 1, then the relocation sections, `.symtab`, `.strtab` and, when a
    /// symbol needs it, `.symtab_shndx`.
    pub fn sections(&self, f: Fmt) -> Vec<Sec> {
        let index = |name: &str| self.secs.iter().position(|s| s.0 == name).unwrap() as u32 + 1;
        let symtab = (self.secs.len() + self.relas.len()) as u32 + 1;
        let mut out: Vec<Sec> = self.secs.iter().map(|s| sec(s.0, s.1.clone())).collect();
        for (target, relas) in &self.relas {
            let mut data = Vec::new();
            for r in relas {
                f.w64(&mut data, r.offset);
                f.w64(&mut data, (u64::from(r.sym) << 32) | u64::from(r.kind));
                f.w64(&mut data, u64::from_ne_bytes(r.addend.to_ne_bytes()));
            }
            let mut s = sec(&format!(".rela{target}"), data);
            s.kind = 4;
            s.link = symtab;
            s.info = index(target);
            out.push(s);
        }
        let mut table = vec![0u8; 24];
        let mut strtab = vec![0u8];
        let mut extended = vec![0u32];
        for s in &self.syms {
            f.w32(&mut table, strtab.len() as u32);
            strtab.extend_from_slice(s.name.as_bytes());
            strtab.push(0);
            table.push(s.info);
            table.push(0);
            let (shndx, real) = match &s.shn {
                Shn::Undef => (0, 0),
                Shn::Abs => (0xfff1, 0),
                Shn::Sec(n) => (index(n) as u16, 0),
                Shn::Extended(n) => (0xffff, index(n)),
                Shn::Raw(x) => (*x, 0),
            };
            extended.push(real);
            f.w16(&mut table, shndx);
            f.w64(&mut table, s.value);
            f.w64(&mut table, 0);
        }
        let mut s = sec(".symtab", table);
        s.kind = 2;
        s.link = symtab + 1;
        out.push(s);
        let mut s = sec(".strtab", strtab);
        s.kind = 3;
        out.push(s);
        if self.syms.iter().any(|s| matches!(s.shn, Shn::Extended(_))) {
            let mut data = Vec::new();
            for x in extended {
                f.w32(&mut data, x);
            }
            let mut s = sec(".symtab_shndx", data);
            s.kind = 18;
            s.link = symtab;
            out.push(s);
        }
        out
    }

    pub fn file(&self, f: Fmt) -> Vec<u8> {
        build_elf_for(f, 1, self.machine, &self.sections(f))
    }
}

/// The export side of a module as modpost and `ld -r` leave it. `flags` is the v7.1 form: one table and
/// `__kflagstab`.
#[allow(clippy::too_many_lines)]
pub fn ko(f: Fmt, machine: u16, shape: Shape, flags: bool, exports: &[Exp]) -> Obj {
    let mut o = Obj {
        machine,
        secs: vec![(".text", vec![0; 256])],
        relas: Vec::new(),
        syms: Vec::new(),
    };
    let text = o.sym("", 3, Shn::Sec(".text"), 0);
    let mut strings = Vec::new();
    let mut at = Vec::new();
    for e in exports {
        let name = strings.len() as u64;
        strings.extend_from_slice(e.name.as_bytes());
        strings.push(0);
        let ns = strings.len() as u64;
        strings.extend_from_slice(e.ns.as_bytes());
        strings.push(0);
        at.push((name, ns));
    }
    o.secs.push(("__ksymtab_strings", strings));
    let string_section = o.sym("", 3, Shn::Sec("__ksymtab_strings"), 0);
    let word = shape.word();
    let kind = if word == 8 {
        abs64(machine)
    } else {
        pc32(machine)
    };
    let tables: [(&'static str, &'static str, bool); 2] = [
        ("__ksymtab", "__kcrctab", false),
        ("__ksymtab_gpl", "__kcrctab_gpl", true),
    ];
    let mut flag_bytes = Vec::new();
    for (table, crc_table, gpl) in tables {
        let members: Vec<&Exp> = exports
            .iter()
            .enumerate()
            .filter(|(_, e)| if flags { !gpl } else { e.gpl == gpl })
            .map(|(_, e)| e)
            .collect();
        if members.is_empty() {
            continue;
        }
        let mut data = Vec::new();
        let mut relas = Vec::new();
        let mut crcs = Vec::new();
        let mut crc_relas = Vec::new();
        let with_crcs = members.iter().any(|e| !matches!(e.crc, Crc::None));
        for (n, e) in members.into_iter().enumerate() {
            let i = exports.iter().position(|x| x.name == e.name).unwrap();
            let base = data.len() as u64;
            // The file bytes of a relocated field are not the value; RELA ignores them.
            data.resize(data.len() + word * shape.fields(), 0xAA);
            let (sym, addend) = match e.at {
                At::Text(off) => (text, i64::try_from(off).unwrap()),
                At::Func(off) => (o.sym(e.name, 0x12, Shn::Sec(".text"), off), 0),
                At::Abs(v) => (o.sym(e.name, 0x10, Shn::Abs, v), 0),
                At::Undef => (o.sym(e.name, 0x10, Shn::Undef, 0), 0),
            };
            relas.push(Rela {
                offset: base,
                sym,
                kind,
                addend,
            });
            // Names: by the section symbol and an addend, or by a local label, turn about.
            let string = |o: &mut Obj, offset: u64| {
                if n % 2 == 0 {
                    (string_section, i64::try_from(offset).unwrap())
                } else {
                    (o.sym("", 0, Shn::Sec("__ksymtab_strings"), offset), 0)
                }
            };
            let offsets = [at[i].0, at[i].1];
            for (field, &offset) in offsets.iter().enumerate().take(shape.fields() - 1) {
                let (sym, addend) = string(&mut o, offset);
                relas.push(Rela {
                    offset: base + ((field + 1) * word) as u64,
                    sym,
                    kind,
                    addend,
                });
            }
            if flags {
                flag_bytes.push(u8::from(e.gpl));
            }
            if with_crcs {
                let offset = crcs.len() as u64;
                let symbol = match e.crc {
                    Crc::Literal(c) => {
                        f.w32(&mut crcs, c);
                        continue;
                    }
                    Crc::None => {
                        f.w32(&mut crcs, 0);
                        continue;
                    }
                    Crc::Symbol(c) => (0x10, Shn::Abs, u64::from(c)),
                    Crc::Weak => (0x20, Shn::Undef, 0),
                };
                let name = format!("__crc_{}", e.name);
                let sym = o.sym(&name, symbol.0, symbol.1, symbol.2);
                crc_relas.push(Rela {
                    offset,
                    sym,
                    kind: abs32(machine),
                    addend: 0,
                });
                crcs.extend_from_slice(&[0xAA; 4]);
            }
        }
        o.secs.push((table, data));
        o.relas.push((table, relas));
        if with_crcs {
            o.secs.push((crc_table, crcs));
            if !crc_relas.is_empty() {
                o.relas.push((crc_table, crc_relas));
            }
        }
    }
    if flags && !exports.is_empty() {
        o.secs.push(("__kflagstab", flag_bytes));
    }
    o
}
