#!/usr/bin/env python3
"""Ground truth for tests/real_values.rs: where the `value` field of each export points, from binutils alone.

Usage (run where binutils lives, e.g. inside WSL; read-only on the module tree):

    python3 tools/real_truth_values.py KERNEL_DIR OUT_DIR

Writes OUT_DIR/values.tsv and OUT_DIR/values_summary.txt. OUT_DIR must be outside the repository; no module bytes are copied.

Nothing here is kmodkit and nothing is kmod. Per module:

* `readelf -SW` gives section index -> name;
* `readelf -sW` gives symbol number -> (Ndx, type, value, name);
* `readelf -rW` of `.rela__ksymtab` and `.rela__ksymtab_gpl` gives, per relocation, the place (offset in the table), the
  symbol number (the high half of r_info) and the addend. In an entry of three 4-byte fields the relocation at
  offset 12 * i is the `value` field and the one at 12 * i + 4 is the `name` field (its target is an offset into
  `__ksymtab_strings`, read with `readelf -x`, and gives the export's name);
* the `value` target is symbol + addend: the symbol's Ndx names the section (or ABS, or UND for an undefined symbol)
  and `st_value + addend` is the offset (for a place-relative field the operation is S + A - P and the kernel adds P back).

values.tsv is line oriented, tab separated:

    M relpath
    V table(ksymtab|ksymtab_gpl) ordinal name kind(S|A|U) section_or_symbol offset_or_value_hex

kind S: `section_or_symbol` is the section name, the offset is decimal-free hex of `st_value + addend`;
kind A: an absolute value (hex, wrapped to 64 bits); kind U: the undefined symbol's name, the addend in hex.
"""

from __future__ import annotations

import re
import subprocess
import sys
from pathlib import Path

SEC = re.compile(r"^\s*\[\s*(\d+)\]\s+(\S+)\s+(\S+)\s+([0-9a-f]+)\s+([0-9a-f]+)\s+([0-9a-f]+)")
SYM = re.compile(r"^\s*(\d+):\s+([0-9a-f]+)\s+(\d+)\s+(\S+)\s+(\S+)\s+(\S+)\s+(\S+)\s?(.*)$")
REL_HEAD = re.compile(r"^Relocation section '([^']+)' at offset")
REL_ROW = re.compile(r"^([0-9a-f]{16})\s+([0-9a-f]{16})\s+(\S+)\s*(.*)$")
M64 = (1 << 64) - 1


def run(*cmd: str) -> str:
    return subprocess.run(cmd, capture_output=True, check=False).stdout.decode("utf-8", "replace")


def section_names(path: str) -> dict[int, str]:
    out = {}
    for line in run("readelf", "-SW", path).splitlines():
        m = SEC.match(line)
        if m:
            out[int(m.group(1))] = m.group(2)
    return out


def symbols(path: str) -> dict[int, tuple[str, str, int, str]]:
    """number -> (ndx, type, st_value, name)"""
    out = {}
    for line in run("readelf", "-sW", path).splitlines():
        m = SYM.match(line)
        if m:
            out[int(m.group(1))] = (m.group(7), m.group(4), int(m.group(2), 16), m.group(8))
    return out


def strings_dump(path: str) -> bytes:
    cur, got = False, bytearray()
    for line in run("readelf", "-x", "__ksymtab_strings", path).splitlines():
        if line.startswith("Hex dump of section"):
            cur = True
        elif cur and line.startswith("  0x"):
            got += bytes.fromhex("".join(line[13:49].split()))
    return bytes(got)


def relocs(path: str) -> dict[str, list[tuple[int, int, int]]]:
    """table name -> [(offset, symbol number, addend)] for .rela__ksymtab and .rela__ksymtab_gpl"""
    out: dict[str, list] = {}
    cur = None
    for line in run("readelf", "-rW", path).splitlines():
        h = REL_HEAD.match(line)
        if h:
            cur = h.group(1)[len(".rela") :] if h.group(1) in (".rela__ksymtab", ".rela__ksymtab_gpl") else None
            if cur:
                out[cur] = []
            continue
        if cur is None:
            continue
        m = REL_ROW.match(line)
        if not m:
            continue
        sym = int(m.group(2), 16) >> 32
        rest = m.group(4)
        am = re.search(r"([+-]) ([0-9a-f]+)$", rest)
        if am:
            addend = int(am.group(2), 16) * (1 if am.group(1) == "+" else -1)
        else:
            addend = int(rest.split()[-1], 16) if sym == 0 and rest.strip() else 0
        out[cur].append((int(m.group(1), 16), sym, addend))
    return out


def cstr(buf: bytes, off: int) -> str:
    return buf[off : buf.index(b"\0", off)].decode("latin-1")


def one(path: Path, kdir: Path, summary: list[str]) -> list[str]:
    p = str(path)
    rel = path.relative_to(kdir).as_posix()
    rels = relocs(p)
    out = [f"M\t{rel}"]
    if not rels:
        return out
    secs, syms, strings = section_names(p), symbols(p), strings_dump(p)
    for table in ("__ksymtab", "__ksymtab_gpl"):
        rs = rels.get(table)
        if not rs:
            continue
        at = {o: (s, a) for (o, s, a) in rs}
        if len(at) != len(rs):
            summary.append(f"{rel}: {table}: {len(rs)} relocations do not pair")
            continue
        # three fields per entry (value, name, namespace) on 6.6 x86-64; the stride is the offset of the second entry's value
        stride = 12 if len(rs) % 3 == 0 and (12 in at) else 8
        for i in range(len(rs) // (stride // 4)):
            vs, va = at[i * stride]
            ns, na = at[i * stride + 4]
            name_sym = syms[ns]
            name = cstr(strings, name_sym[2] + na)
            if vs == 0:
                out.append(f"V\t{table}\t{i}\t{name}\tA\t-\t{va & M64:x}")
                continue
            ndx, typ, value, sname = syms[vs]
            if ndx == "UND":
                out.append(f"V\t{table}\t{i}\t{name}\tU\t{sname}\t{va & M64:x}")
            elif ndx == "ABS":
                out.append(f"V\t{table}\t{i}\t{name}\tA\t-\t{(value + va) & M64:x}")
            elif ndx.isdigit():
                out.append(f"V\t{table}\t{i}\t{name}\tS\t{secs[int(ndx)]}\t{(value + va) & M64:x}")
            else:
                summary.append(f"{rel}: {table}[{i}] {name}: symbol {vs} has Ndx {ndx}")
    return out


def main() -> None:
    kdir, outdir = Path(sys.argv[1]), Path(sys.argv[2])
    outdir.mkdir(parents=True, exist_ok=True)
    summary: list[str] = []
    lines: list[str] = []
    mods = sorted(kdir.rglob("*.ko"))
    for m in mods:
        lines += one(m, kdir, summary)
    (outdir / "values.tsv").write_text("\n".join(lines) + "\n", encoding="utf-8")
    kinds: dict[str, int] = {}
    for ln in lines:
        if ln[0] == "V":
            k = ln.split("\t")[4]
            kinds[k] = kinds.get(k, 0) + 1
    summary.insert(0, f"{len(mods)} modules; value kinds {kinds}")
    (outdir / "values_summary.txt").write_text("\n".join(summary) + "\n", encoding="utf-8")
    print("\n".join(summary[:40]))


main()
