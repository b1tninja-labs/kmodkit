#!/usr/bin/env python3
"""Build real-toolchain `.ko`-shaped objects for tests/real_arm64.rs, and write the ground truth for them.

Usage (inside WSL or any Linux with clang, ld.lld and llvm-readelf; Python standard library only):

    python3 tools/real_arm64_build.py OUT_DIR

OUT_DIR must be outside the kmodkit repository (the script refuses otherwise) and is created if missing. The kernel sources it
reads are downloaded from raw.githubusercontent.com into OUT_DIR/src (tags v6.12 and v7.3, include/linux/export.h,
export-internal.h, scripts/module.lds.S, arch/arm64/include/asm/module.lds.h, include/asm-generic/codetag.lds.h and the
modpost.c line that prints the tables, for the record). They are GPL: they are build inputs only and never go into the repository.

What it builds, for each kernel tag x target x entry form (18 objects):

* `kmk.c`, a small translation unit that exports 12 symbols with the real `EXPORT_SYMBOL*` macros of that tag
  (functions, data, `const` data, bss; GPL and plain; with and without a namespace) -> `kmk.o`;
* `kmk.mod.c`, written the way modpost writes the export tables of a `.mod.c` (`KSYMTAB_FUNC/DATA`, `SYMBOL_CRC`, and for v7.x
  `SYMBOL_FLAGS`), including the real `<linux/export-internal.h>` of that tag -> `kmk.mod.o`;
* `kmk.ko`, `ld.lld -r -T module.lds kmk.o kmk.mod.o`, with `module.lds` the preprocessed `scripts/module.lds.S` of that tag.

Targets: arm64 little endian (`aarch64`), arm64 big endian (`aarch64_be`), x86-64 (control). Entry forms: `prel32` (what both
architectures select, `CONFIG_HAVE_ARCH_PREL32_RELOCATIONS`) and `abs` (the 64-bit pointer form of `export-internal.h`, which
neither architecture selects in a real kernel; built to exercise the reader's other path with real relocations), and `prel32-fs`
(`prel32` compiled with -ffunction-sections -fdata-sections, so every value lands in its own input section; only the v7.3 script
merges them back into `.text`, `.data`, `.rodata` and `.bss`).

What is stubbed (written by this script, in OUT_DIR/stubs): `linux/compiler.h` (only `__ADDRESSABLE` and `__used`),
`linux/linkage.h` (only `ASM_NL` as `;`), `linux/stringify.h`, `linux/types.h` (empty), `asm/module.lds.h` for x86-64 (empty, as
`asm-generic/module.lds.h`). Everything else is the kernel's own text.

Ground truth: `llvm-readelf` (sections, symbols, relocations, hex dumps) over the linked `.ko`, decoded here; kmodkit is not
involved. The result is compared with what the generator meant to emit, and the build fails if the two differ, so a truth
that disagrees with the intent cannot be written. Writes OUT_DIR/truth.tsv and OUT_DIR/obj/<id>/kmk.ko (one directory per object).

truth.tsv, tab separated:

    M id relpath machine endian form layout(ksymtab entry fields) gpl_mode(tables|flags)
    R relocation-type-name count      (over the export tables of that object)
    E ordinal table name namespace crc gpl section offset

`namespace` is `-` for none; `crc` is hex; `gpl` is 0 or 1; `table` is the section the entry is in; `section`/`offset` is
where the value field points (`st_value` + addend inside the symbol's section), offset in hex.
"""

from __future__ import annotations

import json
import re
import shutil
import subprocess
import sys
import time
import urllib.request
from pathlib import Path

RAW = "https://raw.githubusercontent.com/torvalds/linux"
TAGS = ["v6.12", "v7.3"]
FILES = [
    "include/linux/export.h",
    "include/linux/export-internal.h",
    "scripts/module.lds.S",
    "scripts/mod/modpost.c",
    "arch/arm64/include/asm/module.lds.h",
    "include/asm-generic/codetag.lds.h",
]
TARGETS = {
    # id: (clang target, ELF machine, endian, extra cflags)
    "arm64": ("aarch64-linux-gnu", "AArch64", "little", ["-mgeneral-regs-only"]),
    "arm64be": ("aarch64_be-linux-gnu", "AArch64", "big", ["-mgeneral-regs-only"]),
    "x86_64": ("x86_64-linux-gnu", "X86-64", "little", ["-mcmodel=kernel", "-mno-red-zone", "-mno-sse"]),
}
# the third form is `prel32` with -ffunction-sections -fdata-sections, as CONFIG_LTO_CLANG or dead-code elimination builds do
FORMS = ["prel32", "abs", "prel32-fs"]

# name, kind (func|data|rodata|bss), gpl, namespace ("" none), crc
EXPORTS = [
    ("kmk_add", "func", False, "", 0x1A2B3C4D),
    ("kmk_mul_gpl", "func", True, "", 0xDEADBEEF),
    ("kmk_table", "data", False, "", 0x00000001),
    ("kmk_conf_gpl", "rodata", True, "", 0x80000000),
    ("kmk_counter", "bss", False, "", 0xFFFFFFFF),
    ("kmk_ns_fn", "func", False, "KMK_NS", 0x01020304),
    ("kmk_ns_gpl_data", "data", True, "KMK_NS_GPL", 0xA0B0C0D0),
    ("kmk_ns_rodata", "rodata", False, "KMK_NS", 0x0),
    ("kmk_zzz_last_bss_gpl", "bss", True, "", 0x12345678),
    ("a_first_func", "func", False, "", 0x0F0E0D0C),
    ("kmk_a_rather_long_exported_symbol_name_to_cross_alignments_0123456789", "func", True, "", 0x55AA55AA),
    ("kmk_peer_only_gpl", "func", True, "module:kmk_peer", 0xCAFEBABE),
]

STUBS = {
    "linux/compiler.h": """\
#define __used __attribute__((__used__))
#define ___ADDRESSABLE(sym, __attrs) \\
	static void *__PASTE(__addressable_, __COUNTER__) __used __attrs = (void *)&sym;
#define __PASTE(a, b) __PASTE2(a, b)
#define __PASTE2(a, b) a##b
#define __ADDRESSABLE(sym) ___ADDRESSABLE(sym, __attribute__((__section__(".discard.addressable"))))
""",
    "linux/linkage.h": "#define ASM_NL ;\n",
    "linux/stringify.h": "#define __stringify_1(x...) #x\n#define __stringify(x...) __stringify_1(x)\n",
    "linux/types.h": "",
    "asm/module.lds.h": "",
}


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


def c_source(tag: str) -> str:
    v7 = tag.startswith("v7")
    out = ['#include <linux/export.h>', "", '#define __MODULE_INFO(tag, name, info) \\',
           'static const char __UNIQUE_ID_##name[] __used __attribute__((section(".modinfo"), unused, aligned(1))) = #tag "=" info',
           '__MODULE_INFO(name, name, "kmk");', ""]
    for n, kind, gpl, ns, _ in EXPORTS:
        if kind == "func":
            out.append(f"int {n}(int a, int b) {{ return a + b + {len(n)}; }}")
        elif kind == "data":
            out.append(f"int {n}[4] = {{ 1, 2, 3, {len(n)} }};")
        elif kind == "rodata":
            out.append(f"const char {n}[] = \"{n}\";")
        else:
            out.append(f"int {n}[2];")
        if ns.startswith("module:"):
            if not v7:
                continue
            out.append(f'EXPORT_SYMBOL_FOR_MODULES({n}, "{ns[7:]}");')
        elif ns:
            arg = f'"{ns}"' if v7 else ns
            out.append(f"EXPORT_SYMBOL_NS{'_GPL' if gpl else ''}({n}, {arg});")
        else:
            out.append(f"EXPORT_SYMBOL{'_GPL' if gpl else ''}({n});")
    return "\n".join(out) + "\n"


def exports_for(tag: str):
    # the v6.12 macro set has no EXPORT_SYMBOL_FOR_MODULES
    return [e for e in EXPORTS if tag.startswith("v7") or not e[3].startswith("module:")]


def mod_c(tag: str) -> str:
    """The export tables as modpost's add_exported_symbols prints them (v6.12 and v7.3, modpost.c read, not copied)."""
    v7 = tag.startswith("v7")
    out = ['#include <linux/export-internal.h>', ""]
    ex = exports_for(tag)
    for n, kind, gpl, ns, _ in ex:
        fn = "FUNC" if kind == "func" else "DATA"
        if v7:
            out.append(f'KSYMTAB_{fn}({n}, "{ns}");')
            out.append(f"SYMBOL_FLAGS({n}, 0x{1 if gpl else 0:02x});")
        else:
            out.append(f'KSYMTAB_{fn}({n}, "{"_gpl" if gpl else ""}", "{ns}");')
    out.append("")
    for n, _k, gpl, _ns, crc in ex:
        if v7:
            out.append(f"SYMBOL_CRC({n}, 0x{crc:08x});")
        else:
            out.append(f'SYMBOL_CRC({n}, 0x{crc:08x}, "{"_gpl" if gpl else ""}");')
    return "\n".join(out) + "\n"


def build_one(out: Path, tag: str, tid: str, form: str) -> Path:
    target, _m, _e, flags = TARGETS[tid]
    src = out / "src" / tag
    stubs = out / "stubs"
    work = out / "obj" / f"{tag}-{tid}-{form}"
    work.mkdir(parents=True, exist_ok=True)
    cfg = ["-DCONFIG_64BIT=1", "-D__KERNEL__"]
    if form.endswith("-fs"):
        cfg += ["-ffunction-sections", "-fdata-sections"]
    if form.startswith("prel32"):
        cfg.append("-DCONFIG_HAVE_ARCH_PREL32_RELOCATIONS=1")
    common = ["clang", f"--target={target}", "-O2", "-fno-pic", "-fno-PIE", "-ffreestanding", "-nostdinc",
              "-fno-asynchronous-unwind-tables", "-fno-unwind-tables", "-Wno-unknown-attributes", *flags, *cfg,
              f"-I{stubs}", f"-I{src / 'include'}"]
    (work / "kmk.c").write_text(c_source(tag))
    (work / "kmk.mod.c").write_text(mod_c(tag))
    sh([*common, "-c", "kmk.c", "-o", "kmk.o"], cwd=work)
    sh([*common, "-c", "kmk.mod.c", "-o", "kmk.mod.o"], cwd=work)
    # module.lds: the kernel preprocesses scripts/module.lds.S with the arch include path
    inc = [f"-I{stubs}"]
    if tid.startswith("arm64"):
        inc = [f"-I{src / 'arch/arm64/include'}"]  # asm/module.lds.h of the arch
    lds = sh(["clang", "-E", "-P", "-x", "c", "-D__ASSEMBLY__", "-DLINKER_SCRIPT", "-nostdinc", *inc,
              f"-I{src / 'include'}", str(src / "scripts/module.lds.S")])
    (work / "module.lds").write_text(lds)
    sh(["ld.lld", "-r", "-T", "module.lds", "kmk.o", "kmk.mod.o", "-o", "kmk.ko"], cwd=work)
    return work / "kmk.ko"


# ---------------------------------------------------------------- ground truth from llvm-readelf


def readelf_json(path: Path, *opts: str) -> dict:
    return json.loads(sh(["llvm-readelf", "--elf-output-style=JSON", *opts, str(path)]))[0]


def hexdump(path: Path, section: str) -> bytes:
    """`llvm-readelf -x`: up to four 8-digit groups after the address, then the ASCII column."""
    text = sh(["llvm-readelf", "-x", section, str(path)])
    raw = bytearray()
    for line in text.splitlines():
        m = re.match(r"^0x[0-9a-f]{8} (.{35})", line)
        if m:
            raw += bytes.fromhex(m.group(1).replace(" ", ""))
    return bytes(raw)


def truth_for(path: Path, tag: str):
    """Decode the export tables of one linked object with llvm-readelf only. Returns (summary, entries)."""
    v7 = tag.startswith("v7")
    fmt = readelf_json(path, "-h")["FileSummary"]["Format"]
    big = "big" in fmt
    sections = {}
    for s in readelf_json(path, "-S")["Sections"]:
        s = s["Section"]
        sections[s["Index"]] = s
    by_name = {s["Name"]["Name"]: i for i, s in sections.items()}
    symbols = [s["Symbol"] for s in readelf_json(path, "-s")["Symbols"]]
    rels = {r["SectionIndex"]: [x["Relocation"] for x in r["Relocs"]] for r in readelf_json(path, "-r")["Relocations"]}
    strings = hexdump(path, "__ksymtab_strings")

    def target(r):
        """Section name, offset of S + A, for the symbol a relocation names."""
        s = symbols[r["Symbol"]["Value"]]
        return s["Section"]["Name"], s["Value"] + r["Addend"], s

    def cstring(r) -> str:
        sec, off, _ = target(r)
        assert sec == "__ksymtab_strings", (sec, off)
        return strings[off : strings.index(b"\0", off)].decode()

    def words(table: str) -> list[int]:
        data = hexdump(path, table)
        return [int.from_bytes(data[i : i + 4], "big" if big else "little") for i in range(0, len(data), 4)]

    flags = hexdump(path, "__kflagstab") if v7 else b""
    entries, types, layout, word = [], {}, None, None
    tables = ["__ksymtab"] if v7 else ["__ksymtab", "__ksymtab_gpl"]
    for table in tables:
        if table not in by_name:
            continue
        rs = rels[by_name[".rela" + table]]
        for r in rs:
            types[r["Type"]["Name"]] = types.get(r["Type"]["Name"], 0) + 1
        kind = rs[0]["Type"]["Name"]
        word = 4 if kind in ("R_AARCH64_PREL32", "R_X86_64_PC32") else 8
        assert all(r["Type"]["Name"] == kind for r in rs), kind
        size = sections[by_name[table]]["Size"]
        assert size % (3 * word) == 0, (table, size)
        at = {r["Offset"]: r for r in rs}
        crcs = words("__kcrctab" + ("_gpl" if table.endswith("_gpl") else ""))
        assert len(crcs) == size // (3 * word), (table, len(crcs), size)
        layout = f"{word * 8}x3"
        for i in range(size // (3 * word)):
            v, n, ns = (at[i * 3 * word + k * word] for k in range(3))
            vsec, voff, _ = target(v)
            if v7:
                gpl = flags[len(entries)] & 1
                assert flags[len(entries)] in (0, 1)
            else:
                gpl = 1 if table.endswith("_gpl") else 0
            entries.append((table, cstring(n), cstring(ns) or "-", crcs[i], gpl, vsec, voff))
    if v7:
        assert len(flags) == len(entries)
    return {"endian": "big" if big else "little", "layout": layout, "types": types, "gpl_mode": "flags" if v7 else "tables"}, entries, symbols


def intended(tag: str, form: str):
    """name -> (namespace, crc, gpl, value section). With per-symbol sections only the v7.x script merges them back."""
    ex = exports_for(tag)
    sec = {"func": ".text", "data": ".data", "rodata": ".rodata", "bss": ".bss"}
    split = form.endswith("-fs") and not tag.startswith("v7")
    return {n: (ns or "-", crc, 1 if gpl else 0, f"{sec[k]}.{n}" if split else sec[k]) for n, k, gpl, ns, crc in ex}


def check_intent(tag: str, form: str, entries, symbols, label: str) -> None:
    """The truth must agree with what the generator meant to emit and with the module's own global symbols."""
    want = intended(tag, form)
    assert sorted(e[1] for e in entries) == sorted(want), label
    glob = {s["Name"]["Name"]: (s["Section"]["Name"], s["Value"]) for s in symbols if s["Binding"]["Name"] == "Global"}
    for table, name, ns, crc, gpl, vsec, voff in entries:
        w = want[name]
        got = (ns, crc, gpl, vsec)
        assert got == w, f"{label}: {name}: truth {got} but intent {w}"
        assert glob[name] == (vsec, voff), f"{label}: {name}: relocation says {(vsec, voff)}, symtab says {glob[name]}"
    names = [e[1] for e in entries if e[0] == "__ksymtab"]
    assert names == sorted(names), f"{label}: __ksymtab not sorted"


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
    for name, text in STUBS.items():
        p = out / "stubs" / name
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(text)
    rows = []
    for tag in TAGS:
        for tid, (_t, machine, endian, _f) in TARGETS.items():
            for form in FORMS:
                oid = f"{tag}-{tid}-{form}"
                ko = build_one(out, tag, tid, form)
                summary, entries, symbols = truth_for(ko, tag)
                assert summary["endian"] == endian, oid
                check_intent(tag, form, entries, symbols, oid)
                want_types = {"prel32": {"arm64": "R_AARCH64_PREL32", "arm64be": "R_AARCH64_PREL32", "x86_64": "R_X86_64_PC32"},
                              "abs": {"arm64": "R_AARCH64_ABS64", "arm64be": "R_AARCH64_ABS64", "x86_64": "R_X86_64_64"}}[form.split("-")[0]][tid]
                assert set(summary["types"]) == {want_types}, (oid, summary["types"])
                rows.append((oid, str(ko.relative_to(out)), machine, summary, entries))
                print(f"{oid}: {len(entries)} exports, {summary['types']}")
    with (out / "truth.tsv").open("w") as f:
        for oid, rel, machine, s, entries in rows:
            f.write("\t".join(["M", oid, rel, machine, s["endian"], s["layout"], s["gpl_mode"]]) + "\n")
            for t, c in sorted(s["types"].items()):
                f.write(f"R\t{t}\t{c}\n")
            for i, (table, name, ns, crc, gpl, vsec, voff) in enumerate(entries):
                f.write("\t".join(["E", str(i), table, name, ns, f"{crc:08x}", str(gpl), vsec, f"{voff:x}"]) + "\n")
    print(f"wrote {out / 'truth.tsv'}")


if __name__ == "__main__":
    main()
