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
}

pub fn sec(name: &str, data: Vec<u8>) -> Sec {
    Sec {
        name: name.to_string(),
        kind: 1,
        data,
    }
}

/// An ET_REL (or other `etype`) file: header, section bodies, `.shstrtab`, then the section header table.
pub fn build_elf(f: Fmt, etype: u16, secs: &[Sec]) -> Vec<u8> {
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
    f.w16(&mut v, if f.elf32 { 3 } else { 62 });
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
    let hdr = |v: &mut Vec<u8>, name: u32, kind: u32, off: u64, size: u64| {
        f.w32(v, name);
        f.w32(v, kind);
        f.wword(v, 0); // flags
        f.wword(v, 0); // addr
        f.wword(v, off);
        f.wword(v, size);
        f.w32(v, 0); // link
        f.w32(v, 0); // info
        f.wword(v, 1); // addralign
        f.wword(v, 0); // entsize
    };
    hdr(&mut v, 0, 0, 0, 0);
    for (i, s) in secs.iter().enumerate() {
        hdr(
            &mut v,
            name_off[i + 1],
            s.kind,
            offs[i + 1],
            s.data.len() as u64,
        );
    }
    hdr(&mut v, strtab_name, 3, str_off, shstr.len() as u64);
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
