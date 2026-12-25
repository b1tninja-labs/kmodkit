#!/usr/bin/env python3
"""Build real-toolchain `.ko`-shaped ELF32 and big-endian objects for tests/real_elf32.rs, with their ground truth.

Usage (inside WSL or any Linux with clang, ld.lld, llvm-readelf, gcc, the openssl command and its headers):

    python3 tools/real_elf32_build.py OUT_DIR

OUT_DIR must be outside the kmodkit repository (the script refuses otherwise) and is created if missing. Kernel files are
downloaded from raw.githubusercontent.com into OUT_DIR/src (tags v6.12, v6.14, v7.3). They are GPL: build inputs only, they
never go into the repository. Standard library only.

What it builds, per kernel tag x target (nine targets: ELF32 LE and BE, ELF64 LE and BE):

* `kmk.c`, a module translation unit with `init_module` and `cleanup_module` (and, in the `exports` forms, symbols exported
  with the real `EXPORT_SYMBOL*` macros of the tag);
* `kmk.mod.c`, written the way modpost writes it (`add_header`, `add_versions`, `add_extended_versions`, `add_depends`,
  `add_srcversion`: read, not copied), with `__this_module` in `.gnu.linkonce.this_module`;
* `common.c`, the `vermagic` and `retpoline` strings the way `scripts/module-common.c` emits them;
* `kmk.ko`, `ld.lld -r -T module.lds`, `module.lds` being `scripts/module.lds.S` of the tag, preprocessed;
* `kmk.ko.signed`, the same signed with `scripts/sign-file.c` of v6.12, compiled unmodified, with a throwaway key.

From the kernel: the text of `enum module_state`, `struct list_head`, the head of `struct module` up to `name[]`,
`MODULE_NAME_LEN`, `struct modversion_info`, the `MODULE_INFO` macros (cut out of the fetched headers by this script),
`export.h`, `export-internal.h` and `module.lds.S`. Stubbed: the rest of `struct module` (`init`, `exit`, `arch` and 64
bytes of padding; the real tail depends on the config), `struct mod_arch_specific` (one int), `asm/module.lds.h` (empty for
every target), `compiler.h`, `linkage.h`, `stringify.h`, the vermagic and retpoline values.

Ground truth is `llvm-readelf` over the linked file (sections, symbols, hex dumps), decoded here; the signature truth is the
sizes of the unsigned file and of the `.p7s` that sign-file saved. kmodkit is not involved. Every decoded value is compared
with what the generator meant to emit and the build fails if they differ.

truth.tsv, tab separated:

    M id relpath class(32|64) endian machine
    T offset section_size name          (.gnu.linkonce.this_module: offset of the first non-zero byte)
    I key value                         (.modinfo, in file order)
    V crc_word name                     (__versions, in order; crc_word hex)
    X crc name                          (__version_ext_*, in order)
    E count                             (export tables: number of __kcrctab words; 0 when there is no table)
    S relpath signed_len sig_len
"""

from __future__ import annotations

import json
import re
import subprocess
import sys
import time
import urllib.request
from pathlib import Path

RAW = "https://raw.githubusercontent.com/torvalds/linux"
TAGS = ["v6.12", "v6.14", "v7.3"]
FILES = [
    "include/linux/module.h",
    "include/linux/moduleparam.h",
    "include/linux/types.h",
    "include/linux/export.h",
    "include/linux/export-internal.h",
    "scripts/module.lds.S",
    "scripts/mod/modpost.c",
    "include/asm-generic/codetag.lds.h",
]
SIGN_FILES = ["scripts/sign-file.c", "scripts/ssl-common.h"]  # from v6.12

# id: (clang target, ELF class, endian, extra cflags)
TARGETS = {
    "i386": ("i386-linux-gnu", 32, "little", []),
    "arm": ("arm-linux-gnueabi", 32, "little", []),
    "armeb": ("armeb-linux-gnueabi", 32, "big", []),
    "ppc": ("powerpc-linux-gnu", 32, "big", []),
    "mips": ("mips-linux-gnu", 32, "big", ["-mno-abicalls"]),
    "x86_64": ("x86_64-linux-gnu", 64, "little", ["-mcmodel=kernel", "-mno-red-zone", "-mno-sse"]),
    "arm64": ("aarch64-linux-gnu", 64, "little", ["-mgeneral-regs-only"]),
    "arm64be": ("aarch64_be-linux-gnu", 64, "big", ["-mgeneral-regs-only"]),
    "ppc64": ("powerpc64-linux-gnu", 64, "big", []),
}
# (form, tags, long module name, basic __versions, extended pair, exports)
FORMS = [
    ("basic", ["v6.12"], True, True, False, False),
    ("short", ["v6.12"], False, True, False, False),
    ("exports", ["v6.12", "v7.3"], False, True, False, True),
    ("both", ["v6.14", "v7.3"], True, True, True, False),
    ("extonly", ["v6.14", "v7.3"], True, False, True, False),
]
EXPORT_NAMES = ["kmk_a", "kmk_b_gpl", "kmk_c"]
VERMAGIC = "6.12.0-kmk SMP mod_unload modversions "


def sh(cmd: list[str], **kw) -> str:
    r = subprocess.run(cmd, capture_output=True, text=True, **kw)
    if r.returncode:
        sys.exit(f"command failed: {' '.join(cmd)}\n{r.stdout}{r.stderr}")
    return r.stdout


def fetch(tag: str, rel: str, dest: Path) -> None:
    if dest.exists() and dest.stat().st_size:
        return
    dest.parent.mkdir(parents=True, exist_ok=True)
    for attempt in range(8):
        try:
            with urllib.request.urlopen(f"{RAW}/{tag}/{rel}", timeout=60) as r:
                dest.write_bytes(r.read())
            return
        except Exception as e:  # rate limits (429) and the network
            print(f"fetch {tag}/{rel}: {e}; retry", file=sys.stderr)
            time.sleep(5 * (attempt + 1))
    sys.exit(f"could not fetch {tag}/{rel}")


def cut(text: str, start: str, end: str) -> str:
    """The lines from the one matching `start` to the first at or after it matching `end`, both included."""
    lines = text.splitlines()
    a = next(i for i, ln in enumerate(lines) if re.match(start, ln))
    b = next(i for i in range(a, len(lines)) if re.search(end, lines[i]))
    return "\n".join(lines[a : b + 1]) + "\n"


def macro(text: str, name: str) -> str:
    """A `#define`, with its continuation lines."""
    return cut(text, rf"#define {name}\b", r"[^\\]$|^$")


def stubs(out: Path, tag: str) -> Path:
    src = out / "src" / tag / "include/linux"
    mod = (src / "module.h").read_text()
    par = (src / "moduleparam.h").read_text()
    types = (src / "types.h").read_text()
    v7 = tag.startswith("v7")
    info = macro(par, "MODULE_INFO") if v7 else macro(par, "__MODULE_INFO") + macro(mod, "MODULE_INFO")
    lens = macro(par, "__MODULE_NAME_LEN") if v7 else macro(par, "MAX_PARAM_PREFIX_LEN")
    head = cut(mod, r"struct module \{", r"char name\[MODULE_NAME_LEN\];")
    files = {
        "linux/compiler.h": """\
#ifndef KMK_COMPILER_H
#define KMK_COMPILER_H
#define __used __attribute__((__used__))
#define __visible __attribute__((__externally_visible__))
#define __section(s) __attribute__((__section__(s)))
#define __aligned(n) __attribute__((__aligned__(n)))
#define __PASTE2(a, b) a##b
#define __PASTE(a, b) __PASTE2(a, b)
#define __UNIQUE_ID(p) __PASTE(__PASTE(__unique_, p), __COUNTER__)
#define static_assert(e, m) _Static_assert(e, m)
#define ___ADDRESSABLE(sym, __attrs) static void *__PASTE(__addressable_, __COUNTER__) __used __attrs = (void *)&sym;
#define __ADDRESSABLE(sym) ___ADDRESSABLE(sym, __section(".discard.addressable"))
#endif
""",
        "linux/linkage.h": "#define ASM_NL ;\n",
        "linux/stringify.h": "#define __stringify_1(x...) #x\n#define __stringify(x...) __stringify_1(x)\n",
        "linux/types.h": "#pragma once\ntypedef unsigned int u32;\n" + cut(types, r"struct list_head \{", r"^\};"),
        "linux/module.h": "#pragma once\n#include <linux/compiler.h>\n#include <linux/stringify.h>\n#include <linux/types.h>\n"
        + lens
        + "#define __MODULE_INFO_PREFIX\n"
        + info
        + macro(mod, "MODULE_NAME_LEN")
        + cut(mod, r"struct modversion_info \{", r"^\};")
        + cut(mod, r"enum module_state \{", r"^\};")
        + "struct mod_arch_specific { int kmk_stub; };\n#define MODULE_ARCH_INIT {}\n"
        + head
        + "\t/* stubbed tail */\n\tint (*init)(void);\n\tvoid (*exit)(void);\n\tstruct mod_arch_specific arch;\n"
        + "\tchar kmk_tail[64];\n};\nextern struct module __this_module;\n"
        + "int init_module(void);\nvoid cleanup_module(void);\n",
        "asm/module.lds.h": "",
    }
    d = out / "stubs" / tag
    for name, text in files.items():
        p = d / name
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(text)
    return d


def modname(cls: int, long: bool) -> str:
    """The long name fills `name[MODULE_NAME_LEN]` but for its NUL."""
    if not long:
        return "kmk"
    n = 64 - cls // 8 - 1
    return ("kmk_" + "abcdefghij" * 7)[:n]


def imports(cls: int, ext: bool) -> list[tuple[int, str]]:
    limit = 64 - cls // 8 - 1  # the longest name `__versions` can hold
    out = [
        (0xDEADBEEF, "module_layout"),
        (0x00000000, "kmk_zero_crc"),
        (0x80000000, "kmk_high_bit"),
        (0xFFFFFFFF, "kmk_all_ones"),
        (0x00001234, "kmk_small"),
        (0x01020304, ("kmk_import_" + "0123456789" * 7)[:limit]),
    ]
    if ext:
        out.append((0x0A0B0C0D, "kmk_only_in_the_extended_pair_" + "x" * 90))
    out.append((0x55AA55AA, "kmk_last"))
    return out


def mod_c(tag: str, cls: int, basic: bool, ext: bool, exports: bool) -> str:
    v7, v612 = tag.startswith("v7"), tag == "v6.12"
    out = ["#include <linux/module.h>", "#include <linux/export-internal.h>", "#include <linux/compiler.h>", ""]
    out += ["MODULE_INFO(name, KBUILD_MODNAME);", ""]
    out += ["__visible struct module __this_module", '__section(".gnu.linkonce.this_module") = {', "\t.name = KBUILD_MODNAME,",
            "\t.init = init_module,", "\t.exit = cleanup_module,", "\t.arch = MODULE_ARCH_INIT,", "};"]
    out += ["", 'MODULE_INFO(intree, "Y");']
    if exports:
        for i, n in enumerate(EXPORT_NAMES):
            gpl = n.endswith("_gpl")
            if v7:
                out += [f'KSYMTAB_DATA({n}, "");', f"SYMBOL_FLAGS({n}, 0x{int(gpl):02x});", f"SYMBOL_CRC({n}, 0x{i + 1:08x});"]
            else:
                sec = "_gpl" if gpl else ""
                out += [f'KSYMTAB_DATA({n}, "{sec}", "");', f'SYMBOL_CRC({n}, 0x{i + 1:08x}, "{sec}");']
    syms = imports(cls, ext)
    limit = 64 - cls // 8
    if basic:
        out += ["", "static const struct modversion_info ____versions[]", '__used __section("__versions") = {']
        for crc, n in syms:
            if len(n) >= limit:
                continue  # modpost: only in the extended info
            fmt = f"{crc:#8x}" if v612 and crc else (f"{crc:8d}" if v612 else f"0x{crc:08x}")  # `%#8x` of 0 is "       0"
            out.append(f'\t{{ {fmt}, "{n}" }},')
        out.append("};")
    if ext:
        out += ["", "static const u32 ____version_ext_crcs[]", '__used __section("__version_ext_crcs") = {']
        out += [f"\t0x{crc:08x}," for crc, _ in syms]
        out += ["};", "static const char ____version_ext_names[]", '__used __section("__version_ext_names") =']
        out += [f'\t"{n}\\0"' for _, n in syms]
        out.append(";")
    out += ["", 'MODULE_INFO(depends, "kmk_dep,other_dep");', "", 'MODULE_INFO(alias, "kmk:alias*");',
            "", 'MODULE_INFO(srcversion, "0123456789ABCDEF0123456");']
    return "\n".join(out) + "\n"


def c_source(exports: bool) -> str:
    out = ["#include <linux/module.h>", "#include <linux/export.h>", "",
           "int init_module(void) { return 0; }", "void cleanup_module(void) {}"]
    if exports:
        for i, n in enumerate(EXPORT_NAMES):
            out.append(f"int {n}[2] = {{ {i}, {i} }};")
            out.append(f"EXPORT_SYMBOL{'_GPL' if n.endswith('_gpl') else ''}({n});")
    return "\n".join(out) + "\n"


COMMON_C = '#include <linux/module.h>\nMODULE_INFO(vermagic, "%s");\nMODULE_INFO(retpoline, "Y");\n' % VERMAGIC


def expected_modinfo(name: str) -> list[tuple[str, str]]:
    # link order: kmk.o (nothing), kmk.mod.o, common.o
    return [("name", name), ("intree", "Y"), ("depends", "kmk_dep,other_dep"), ("alias", "kmk:alias*"),
            ("srcversion", "0123456789ABCDEF0123456"), ("vermagic", VERMAGIC), ("retpoline", "Y")]


def build_one(out: Path, stub: Path, tag: str, tid: str, form: tuple) -> Path:
    fname, _tags, long, basic, ext, exports = form
    target, cls, _e, flags = TARGETS[tid]
    src = out / "src" / tag
    work = out / "obj" / f"{tag}-{tid}-{fname}"
    work.mkdir(parents=True, exist_ok=True)
    cfg = ["-D__KERNEL__", "-DMODULE", "-DCONFIG_MODULE_UNLOAD=1", f'-DKBUILD_MODNAME="{modname(cls, long)}"']
    if cls == 64:
        cfg += ["-DCONFIG_64BIT=1", "-DCONFIG_HAVE_ARCH_PREL32_RELOCATIONS=1"]
    common = ["clang", f"--target={target}", "-O2", "-std=gnu11", "-fno-pic", "-fno-PIE", "-ffreestanding", "-nostdinc",
              "-fno-asynchronous-unwind-tables", "-fno-unwind-tables", "-Wno-unknown-attributes", *flags, *cfg,
              f"-I{stub}", f"-I{src / 'include'}"]
    (work / "kmk.c").write_text(c_source(exports))
    (work / "kmk.mod.c").write_text(mod_c(tag, cls, basic, ext, exports))
    (work / "common.c").write_text(COMMON_C)
    for unit in ["kmk", "kmk.mod", "common"]:
        sh([*common, "-c", f"{unit}.c", "-o", f"{unit}.o"], cwd=work)
    lds = sh(["clang", "-E", "-P", "-x", "assembler-with-cpp", "-D__ASSEMBLY__", "-DLINKER_SCRIPT", "-nostdinc", f"-I{stub}",
              f"-I{src / 'include'}", str(src / "scripts/module.lds.S")])
    (work / "module.lds").write_text(lds)
    sh(["ld.lld", "-r", "-T", "module.lds", "kmk.o", "kmk.mod.o", "common.o", "-o", "kmk.ko"], cwd=work)
    return work / "kmk.ko"


# ---------------------------------------------------------------- ground truth from llvm-readelf


def readelf_json(path: Path, *opts: str) -> dict:
    return json.loads(sh(["llvm-readelf", "--elf-output-style=JSON", *opts, str(path)]))[0]


def hexdump(path: Path, section: str) -> bytes:
    """`llvm-readelf -x`: up to four 8-digit groups after the address, then the ASCII column."""
    raw = bytearray()
    for line in sh(["llvm-readelf", "-x", section, str(path)]).splitlines():
        m = re.match(r"^0x[0-9a-f]{8} (.{35})", line)
        if m:
            raw += bytes.fromhex(m.group(1).replace(" ", ""))
    return bytes(raw)


def truth_for(path: Path) -> dict:
    head = readelf_json(path, "-h")
    ident = head["ElfHeader"]["Ident"]
    cls = 64 if ident["Class"]["Name"].startswith("64") else 32
    endian = "little" if ident["DataEncoding"]["Name"].startswith("Little") else "big"
    machine = head["ElfHeader"]["Machine"]["Name"]
    sections = {s["Section"]["Name"]["Name"]: s["Section"] for s in readelf_json(path, "-S")["Sections"]}
    symbols = [s["Symbol"] for s in readelf_json(path, "-s")["Symbols"]]
    symsize = {s["Name"]["Name"]: s["Size"] for s in symbols}

    def data(name: str) -> bytes:
        d = hexdump(path, name)
        assert len(d) == sections[name]["Size"], (path, name, len(d), sections[name]["Size"])
        return d

    def alloc(name: str) -> None:
        flags = [f["Name"] for f in sections[name]["Flags"]["Flags"]]
        assert "SHF_ALLOC" in flags, (path, name, flags)

    this = data(".gnu.linkonce.this_module")
    off = next(i for i, b in enumerate(this) if b)
    name = this[off : this.index(b"\0", off)].decode()
    assert symsize["__this_module"] == len(this), (path, symsize["__this_module"], len(this))

    modinfo = [tuple(s.decode().split("=", 1)) for s in data(".modinfo").split(b"\0") if s]

    word = cls // 8
    versions = []
    if "__versions" in sections:
        alloc("__versions")
        d = data("__versions")
        count = len(d) // 64
        assert symsize["____versions"] == len(d) == count * 64, (path, symsize["____versions"], len(d))
        for i in range(count):
            e = d[i * 64 : (i + 1) * 64]
            versions.append((int.from_bytes(e[:word], endian), e[word : e.index(b"\0", word)].decode()))
    ext = []
    if "__version_ext_crcs" in sections:
        alloc("__version_ext_crcs")
        alloc("__version_ext_names")
        c, n = data("__version_ext_crcs"), data("__version_ext_names")
        names = n.split(b"\0")[: len(c) // 4]
        ext = [(int.from_bytes(c[i * 4 : i * 4 + 4], endian), names[i].decode()) for i in range(len(c) // 4)]
    exports = sum(sections[s]["Size"] // 4 for s in ("__kcrctab", "__kcrctab_gpl") if s in sections)
    return {"class": cls, "endian": endian, "machine": machine, "offset": off, "size": len(this), "name": name,
            "modinfo": modinfo, "versions": versions, "ext": ext, "exports": exports}


def check_intent(t: dict, tid: str, form: tuple, label: str) -> None:
    fname, _tags, long, basic, ext, exports = form
    _t, cls, endian, _f = TARGETS[tid]
    name = modname(cls, long)
    syms = imports(cls, ext)
    want_v = [(c, n) for c, n in syms if basic and len(n) < 64 - cls // 8]
    assert (t["class"], t["endian"]) == (cls, endian), (label, t["class"], t["endian"])
    assert t["name"] == name, (label, t["name"], name)
    assert t["modinfo"] == expected_modinfo(name), (label, t["modinfo"])
    assert t["versions"] == want_v, (label, t["versions"])
    assert t["ext"] == (syms if ext else []), (label, t["ext"])
    assert t["exports"] == (len(EXPORT_NAMES) if exports else 0), (label, fname, t["exports"])


def signer(out: Path):
    """The kernel's sign-file of v6.12, compiled unmodified, and a throwaway key."""
    d = out / "sign"
    d.mkdir(exist_ok=True)
    exe = d / "sign-file"
    sh(["gcc", "-O1", f"-I{out / 'src/v6.12/scripts'}", str(out / "src/v6.12/scripts/sign-file.c"), "-o", str(exe), "-lcrypto"])
    key, cert = d / "key.pem", d / "cert.pem"
    sh(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-subj", "/CN=kmodkit throwaway signer", "-days", "1",
        "-keyout", str(key), "-out", str(cert)])

    def sign(ko: Path) -> tuple[Path, int, int]:
        signed = ko.with_name("kmk.ko.signed")
        sh([str(exe), "-p", "sha256", str(key), str(cert), str(ko), str(signed)])
        p7s = ko.with_name(ko.name + ".p7s")
        signed_len, sig_len = ko.stat().st_size, p7s.stat().st_size
        assert signed.stat().st_size == signed_len + sig_len + 12 + 28, (ko, signed.stat().st_size)
        return signed, signed_len, sig_len

    return sign


def main() -> None:
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    repo = Path(__file__).resolve().parent.parent
    out = Path(sys.argv[1]).resolve()
    if out == repo or repo in out.parents:
        sys.exit(f"refusing: {out} is inside the repository {repo}; give a directory outside it")
    out.mkdir(parents=True, exist_ok=True)
    for tag in TAGS:
        for f in FILES:
            fetch(tag, f, out / "src" / tag / f)
    for f in SIGN_FILES:
        fetch("v6.12", f, out / "src/v6.12" / f)
    stub = {tag: stubs(out, tag) for tag in TAGS}
    sign = signer(out)
    rows, count = [], 0
    for tag in TAGS:
        for tid in TARGETS:
            for form in FORMS:
                if tag not in form[1]:
                    continue
                oid = f"{tag}-{tid}-{form[0]}"
                ko = build_one(out, stub[tag], tag, tid, form)
                t = truth_for(ko)
                check_intent(t, tid, form, oid)
                signed, signed_len, sig_len = sign(ko)
                rows.append(f"M\t{oid}\t{ko.relative_to(out)}\t{t['class']}\t{t['endian']}\t{t['machine']}")
                rows.append(f"T\t{t['offset']}\t{t['size']}\t{t['name']}")
                rows += [f"I\t{k}\t{v}" for k, v in t["modinfo"]]
                rows += [f"V\t{c:x}\t{n}" for c, n in t["versions"]]
                rows += [f"X\t{c:x}\t{n}" for c, n in t["ext"]]
                rows.append(f"E\t{t['exports']}")
                rows.append(f"S\t{signed.relative_to(out)}\t{signed_len}\t{sig_len}")
                count += 1
                print(f"{oid}: class {t['class']} {t['endian']} name at {t['offset']}, {len(t['versions'])} versions, "
                      f"{len(t['ext'])} extended, {t['exports']} exports")
    (out / "truth.tsv").write_text("\n".join(rows) + "\n")
    print(f"wrote {out / 'truth.tsv'} ({count} objects)")


if __name__ == "__main__":
    main()
