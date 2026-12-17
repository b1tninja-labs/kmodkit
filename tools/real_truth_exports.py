#!/usr/bin/env python3
"""Ground truth for tests/real_exports.rs: what kmod and binutils say about every .ko under a kernel directory.

Usage (run where kmod and binutils live, e.g. inside WSL; read-only on the module tree):

    python3 tools/real_truth_exports.py KERNEL_DIR OUT_DIR

Writes OUT_DIR/truth.tsv and OUT_DIR/summary.txt. OUT_DIR must be outside the repository; no module bytes are copied.

Three views per module, none of them kmodkit:

* kmod: `modprobe --show-exports FILE` (every non-empty string of `__ksymtab_strings`, plus a CRC kmod reads only from
  `__crc_*` symbols of `.symtab`) and `modinfo -F name FILE`.
* readelf: the relocations of each `.rela__ksymtab*` section, whose targets are offsets into `__ksymtab_strings`,
  and the literal words of `__kcrctab*` (`readelf -x`); the GPL flag is the table the entry is in.
* readelf: the bytes of `.gnu.linkonce.this_module` at offset 3 * 8 and the `name=` of `.modinfo`.

truth.tsv is line oriented, tab separated:

    M relpath stem modinfo_name this_module_name modinfo_field_name layout_fields
    E name crc_hex8_or_- gpl(0|1) namespace_or_-
    K kmod_string
"""

from __future__ import annotations

import re
import subprocess
import sys
from pathlib import Path

SEC = re.compile(r"^\s*\[\s*(\d+)\]\s+(\S+)\s+(\S+)\s+([0-9a-f]+)\s+([0-9a-f]+)\s+([0-9a-f]+)")
REL_HEAD = re.compile(r"^Relocation section '([^']+)' at offset")
REL_ROW = re.compile(r"^([0-9a-f]{16})\s+([0-9a-f]{16})\s+(\S+)\s+([0-9a-f]{16})\s+(.*)$")


def run(*cmd: str) -> str:
    p = subprocess.run(cmd, capture_output=True, check=False)
    return p.stdout.decode("utf-8", "replace")


def sections(path: str) -> dict[str, int]:
    out = {}
    for line in run("readelf", "-SW", path).splitlines():
        m = SEC.match(line)
        if m and m.group(2) != "NULL":
            out[m.group(2)] = int(m.group(6), 16)  # size
    return out


def hexdump(path: str, names: list[str]) -> dict[str, bytes]:
    """`readelf -x` for each section, as bytes."""
    args = ["readelf"]
    for n in names:
        args += ["-x", n]
    cur, got = None, {}
    for line in run(*args, path).splitlines():
        m = re.match(r"^Hex dump of section '([^']+)':", line)
        if m:
            cur = m.group(1)
            got[cur] = bytearray()
        elif cur and line.startswith("  0x"):
            got[cur] += bytes.fromhex("".join(line[13:49].split()))
    return {k: bytes(v) for k, v in got.items()}


def relocs(path: str, wanted: set[str]) -> dict[str, list[tuple[int, str, int, int]]]:
    """name -> [(offset, type, st_value, addend)], for the relocation sections in `wanted`."""
    out: dict[str, list] = {}
    cur = None
    for line in run("readelf", "-rW", path).splitlines():
        h = REL_HEAD.match(line)
        if h:
            cur = h.group(1) if h.group(1) in wanted else None
            if cur:
                out[cur] = []
            continue
        if cur is None:
            continue
        m = REL_ROW.match(line)
        if not m:
            continue
        rest = m.group(5)
        am = re.search(r"([+-]) ([0-9a-f]+)$", rest)
        addend = int(am.group(2), 16) * (1 if am.group(1) == "+" else -1) if am else 0
        out[cur].append((int(m.group(1), 16), m.group(3), int(m.group(4), 16), addend))
    return out


def cstr(buf: bytes, off: int) -> str:
    end = buf.index(b"\0", off)
    return buf[off:end].decode("latin-1")


def one(path: Path, kdir: Path, summary: list[str]) -> list[str]:
    p = str(path)
    rel = path.relative_to(kdir).as_posix()
    secs = sections(p)
    tabs = [n for n in ("__ksymtab", "__ksymtab_gpl") if n in secs and secs[n] > 0]
    want = ["__ksymtab_strings", ".gnu.linkonce.this_module", ".modinfo"] if "__ksymtab_strings" in secs else []
    want = [n for n in want if n in secs] or [n for n in (".gnu.linkonce.this_module", ".modinfo") if n in secs]
    for t in tabs:
        c = t.replace("ksymtab", "kcrctab")
        if c in secs:
            want.append(c)
    dumps = hexdump(p, want) if want else {}
    this = dumps.get(".gnu.linkonce.this_module", b"")
    this_name = cstr(this, 24) if len(this) > 24 else "-"
    mi = dumps.get(".modinfo", b"")
    field = "-"
    for s in mi.split(b"\0"):
        if s.startswith(b"name="):
            field = s[5:].decode("latin-1")
    strings = dumps.get("__ksymtab_strings", b"")
    rels = relocs(p, {"." + "rela" + t for t in tabs}) if tabs else {}
    exports: list[tuple[str, str, int, str]] = []
    nfields = 0
    for t in tabs:
        rs = rels.get(".rela" + t, [])
        n_rel = len(rs)
        size = secs[t]
        # 4-byte place-relative fields: size / 4 words, three per entry on 6.6 (value, name, namespace)
        words = size // 4
        entries = None
        for f in (3, 2):
            if words % f == 0 and n_rel == words:
                entries, nfields = words // f, f
                break
        if entries is None:
            summary.append(f"{rel}: {t}: cannot pair {n_rel} relocations with {size} bytes")
            continue
        crc_bytes = dumps.get(t.replace("ksymtab", "kcrctab"), b"")
        crcs = [int.from_bytes(crc_bytes[i : i + 4], "little") for i in range(0, len(crc_bytes), 4)]
        if crcs and len(crcs) != entries:
            summary.append(f"{rel}: {t}: {entries} entries but {len(crcs)} crc words")
        by_off = {o: (ty, v, a) for (o, ty, v, a) in rs}
        for i in range(entries):
            ty, v, a = by_off[i * 4 * nfields + 4]
            name = cstr(strings, v + a)
            ns = "-"
            if nfields == 3:
                _, v2, a2 = by_off[i * 12 + 8]
                s = cstr(strings, v2 + a2)
                ns = s if s else "-"
            crc = f"{crcs[i]:08x}" if i < len(crcs) else "-"
            exports.append((name, crc, 1 if t.endswith("_gpl") else 0, ns))
    kmod = [
        ln.split("\t", 1)[1]
        for ln in run("modprobe", "--show-exports", p).splitlines()
        if "\t" in ln
    ]
    mname = run("modinfo", "-F", "name", p).strip() or "-"
    names = {e[0] for e in exports}
    if names - set(kmod):
        summary.append(f"{rel}: readelf names not in kmod: {sorted(names - set(kmod))[:3]}")
    if set(kmod) - names:
        summary.append(f"{rel}: kmod strings that are not export names (namespaces?): {sorted(set(kmod) - names)[:3]}")
    out = [f"M\t{rel}\t{path.name.split('.')[0]}\t{mname}\t{this_name}\t{field}\t{nfields}"]
    out += [f"E\t{n}\t{c}\t{g}\t{ns}" for (n, c, g, ns) in exports]
    out += [f"K\t{k}" for k in kmod]
    return out


def main() -> None:
    kdir, outdir = Path(sys.argv[1]), Path(sys.argv[2])
    outdir.mkdir(parents=True, exist_ok=True)
    summary: list[str] = []
    mods = sorted(kdir.rglob("*.ko"))
    lines: list[str] = []
    for m in mods:
        lines += one(m, kdir, summary)
    (outdir / "truth.tsv").write_text("\n".join(lines) + "\n", encoding="utf-8")
    ver = run("modprobe", "--version").splitlines()[0]
    summary.insert(0, f"{len(mods)} modules; {sum(1 for x in lines if x[0] == 'E')} exports; {ver}")
    (outdir / "summary.txt").write_text("\n".join(summary) + "\n", encoding="utf-8")
    print("\n".join(summary[:40]))


main()
