#!/usr/bin/env python3
"""Writes ground truth for kmodkit's real-module tests (rows real.modinfo, real.versions).

Run on a Windows machine with WSL, from anywhere:

    python tools/real_truth_modinfo.py --out <directory outside the repository> [--distro archlinux] [--kernel <release>]

Standard library only. It never writes under /lib/modules and never uses sudo: everything is read through
kmod (`modinfo -0`, `modprobe --dump-modversions`, `modprobe --show-exports`) and binutils (`readelf`) inside
WSL, and the answer is written to --out on the Windows side. One text file per module, named by the module's
path below `kernel/` with `/` replaced by `__` (suffix `.truth`, line oriented, see `render`), plus `_meta.json` (kernel release, tool versions, counts) and
`_exports.tsv`, a Module.symvers-style table (crc, symbol, module, kind, namespace) built from the exports of all
modules.

Why readelf for exports: kmod 34.4 prints 0x00000000 for every CRC of `--show-exports` on these modules (it does
not read `__kcrctab`), so the export CRC is read from the module's own `__kcrctab[_gpl]` and paired with its
`__ksymtab[_gpl]` entry through the relocation that names `__kstrtab_<symbol>`. kmod's name list is kept as a
cross-check. No part of this uses kmodkit.
"""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
from pathlib import Path
from urllib.parse import quote

# Runs inside WSL (python3 there) and prints one JSON object per line.
HELPER = r'''
import json, os, re, subprocess, sys

root = sys.argv[1]

def run(args):
    p = subprocess.run(args, capture_output=True)
    return p.returncode, p.stdout, p.stderr.decode("utf-8", "replace")

def sections(path):
    _, out, _ = run(["readelf", "-SW", path])
    res = {}
    for line in out.decode("utf-8", "replace").splitlines():
        m = re.match(r"\s*\[\s*\d+\]\s+(\S+)\s+\S+\s+[0-9a-f]+\s+[0-9a-f]+\s+([0-9a-f]+)\s", line)
        if m:
            res[m.group(1)] = int(m.group(2), 16)
    return res

def hexdump(path, name, size):
    _, out, _ = run(["readelf", "-x", name, path])
    data = bytearray()
    for line in out.decode("utf-8", "replace").splitlines():
        if not line.startswith("  0x"):
            continue
        for k in range(4):
            g = line[13 + 9 * k: 13 + 9 * k + 8].strip()
            if g:
                data += bytes.fromhex(g if len(g) % 2 == 0 else g + "0")
    return bytes(data[:size])

def strings_of(path, name):
    _, out, _ = run(["readelf", "-p", name, path])
    res = {}
    for line in out.decode("utf-8", "replace").splitlines():
        m = re.match(r"\s*\[\s*([0-9a-f]+)\]\s\s(.*)$", line)
        if m:
            res[int(m.group(1), 16)] = m.group(2)
    return res

def relocs(path):
    _, out, _ = run(["readelf", "-rW", path])
    cur = None
    rel = {}
    for line in out.decode("utf-8", "replace").splitlines():
        m = re.match(r"Relocation section '\.rela(__ksymtab\w*)'", line)
        if m:
            cur = m.group(1)
            rel[cur] = []
            continue
        if line.startswith("Relocation section"):
            cur = None
            continue
        if cur:
            m = re.match(r"([0-9a-f]{16})\s+[0-9a-f]+\s+(\S+)\s+([0-9a-f]{16})\s+(\S+) ([+-]) ([0-9a-f]+)$", line.strip())
            if m:
                rel[cur].append((int(m.group(1), 16), m.group(2), int(m.group(3), 16), m.group(4),
                                 int(m.group(6), 16) * (1 if m.group(5) == "+" else -1)))
    return rel

def exports_of(path, secs):
    kinds = [s for s in secs if re.fullmatch(r"__ksymtab(_\w+)?", s) and s != "__ksymtab_strings"]
    if not kinds:
        return [], {}
    rel = relocs(path)
    nsstr = strings_of(path, "__ksymtab_strings")
    out = []
    for kind in kinds:
        crcsec = "__kcrctab" + kind[len("__ksymtab"):]
        crcs = hexdump(path, crcsec, secs.get(crcsec, 0)) if crcsec in secs else b""
        by_off = {r[0]: r for r in rel.get(kind, [])}
        n = secs[kind] // 12
        for i in range(n):
            nm = by_off.get(12 * i + 4)
            ns = by_off.get(12 * i + 8)
            if nm is None:
                out.append({"error": "no name relocation", "kind": kind, "index": i})
                continue
            name = nm[3]
            if not name.startswith("__kstrtab_"):
                out.append({"error": "name reloc not __kstrtab_: " + name, "kind": kind, "index": i})
                continue
            crc = int.from_bytes(crcs[4 * i: 4 * i + 4], "little") if len(crcs) >= 4 * i + 4 else None
            nsname = ""
            if ns is not None:
                nsname = nsstr.get(ns[2] + ns[4], "")
            out.append({"name": name[len("__kstrtab_"):], "crc": crc, "kind": kind, "ns": nsname})
    return out, rel

def parse_modinfo0(raw):
    items = []
    for part in raw.split(b"\0"):
        if not part:
            continue
        s = part.decode("utf-8", "replace")
        if s.startswith("filename:"):
            continue
        m = re.match(r"(parm|parmtype|softdep|sig_\w+)?:\s+", s)
        if s.startswith("parm:"):
            items.append(["parm", s[5:].lstrip()])
        else:
            k, _, v = s.partition("=")
            items.append([k, v])
    return items

for dirpath, _, files in os.walk(root):
    for fn in sorted(files):
        if not fn.endswith(".ko"):
            continue
        path = os.path.join(dirpath, fn)
        rel = os.path.relpath(path, root).replace(os.sep, "/")
        secs = sections(path)
        rc, mi, mie = run(["modinfo", "-0", path])
        rcv, ver, vere = run(["modprobe", "--dump-modversions", path])
        rcx, exk, exke = run(["modprobe", "--show-exports", path])
        imports = []
        for line in ver.decode("utf-8", "replace").splitlines():
            crc, _, name = line.partition("\t")
            imports.append([name, int(crc, 16)])
        exp, _ = exports_of(path, secs)
        raw_mi = hexdump(path, ".modinfo", secs[".modinfo"]) if ".modinfo" in secs else b""
        rec = {
            "path": rel,
            "size": os.path.getsize(path),
            "kmod_modinfo_rc": rc,
            "kmod_modinfo": parse_modinfo0(mi),
            "raw_modinfo_hex": raw_mi.hex(),
            "kmod_imports_rc": rcv,
            "kmod_imports": imports,
            "kmod_exports_rc": rcx,
            "kmod_export_names": [l.partition("\t")[2] for l in exk.decode("utf-8", "replace").splitlines()],
            "exports": exp,
            "has_version_ext": any(s.startswith("__version_ext") for s in secs),
            "has_versions": "__versions" in secs,
        }
        print(json.dumps(rec), flush=True)
'''


def q(s: str) -> str:
    """Percent-encodes everything but printable ASCII (space kept) so one record is one tab-separated line."""
    return quote(s, safe=" ")


def render(rec: dict) -> str:
    """The line format tests/real_modinfo.rs reads: a tag, then tab-separated fields.

    F flag value | M key value (kmod's modinfo -0, percent-encoded) | R hex of the raw .modinfo section
    I name crc (kmod's --dump-modversions) | K name (kmod's --show-exports) | E name crc kind namespace (readelf)
    """
    out = [f"F\tpath\t{q(rec['path'])}", f"F\tsize\t{rec['size']}"]
    out.append(f"F\thas_versions\t{int(rec['has_versions'])}")
    out.append(f"F\thas_version_ext\t{int(rec['has_version_ext'])}")
    out.append(f"F\tkmod_rc\t{rec['kmod_modinfo_rc']} {rec['kmod_imports_rc']} {rec['kmod_exports_rc']}")
    out.append(f"R\t{rec['raw_modinfo_hex']}")
    out += [f"M\t{q(k)}\t{q(v)}" for k, v in rec["kmod_modinfo"]]
    out += [f"I\t{q(n)}\t{c:08x}" for n, c in rec["kmod_imports"]]
    out += [f"K\t{q(n)}" for n in rec["kmod_export_names"]]
    for e in rec["exports"]:
        if "error" in e or e["crc"] is None:
            out.append(f"X\t{q(json.dumps(e))}")
        else:
            out.append(f"E\t{q(e['name'])}\t{e['crc']:08x}\t{e['kind']}\t{q(e['ns'])}")
    return "\n".join(out) + "\n"


def wsl(distro: str, *args: str, stdin: bytes | None = None) -> bytes:
    cmd = ["wsl", "-d", distro, "-e", *args]
    return subprocess.run(cmd, input=stdin, capture_output=True, check=True).stdout


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--out", required=True, help="truth directory; must be outside the repository")
    ap.add_argument("--distro", default="archlinux")
    ap.add_argument("--kernel", help="release under /lib/modules (default: uname -r of the distro)")
    a = ap.parse_args()
    out = Path(a.out).resolve()
    repo = Path(__file__).resolve().parent.parent
    if repo in out.parents or out == repo:
        print("refusing to write truth inside the repository", file=sys.stderr)
        return 2
    out.mkdir(parents=True, exist_ok=True)
    kernel = a.kernel or wsl(a.distro, "uname", "-r").decode().strip()
    moddir = f"/lib/modules/{kernel}/kernel"
    meta = {
        "kernel": kernel,
        "modinfo": wsl(a.distro, "sh", "-c", "modinfo -V").decode().strip().splitlines()[0],
        "readelf": wsl(a.distro, "sh", "-c", "readelf --version | head -1").decode().strip(),
        "moddir": moddir,
    }
    print(f"collecting {moddir} ...", file=sys.stderr)
    p = subprocess.Popen(
        ["wsl", "-d", a.distro, "-e", "python3", "-c", HELPER, moddir],
        stdout=subprocess.PIPE,
    )
    recs = []
    assert p.stdout is not None
    for line in p.stdout:
        rec = json.loads(line)
        recs.append(rec)
        name = rec["path"].replace("/", "__") + ".truth"
        (out / name).write_text(render(rec), encoding="utf-8", newline="\n")
        if len(recs) % 100 == 0:
            print(f"  {len(recs)} modules", file=sys.stderr)
    if p.wait() != 0:
        print("helper failed", file=sys.stderr)
        return 1
    # Module.symvers-style table of module exports, in `crc symbol module kind namespace` order.
    lines = []
    for rec in recs:
        mod = Path(rec["path"]).name[: -len(".ko")]
        for e in rec["exports"]:
            if "error" in e or e["crc"] is None:
                continue
            kind = "EXPORT_SYMBOL_GPL" if e["kind"].endswith("_gpl") else "EXPORT_SYMBOL"
            lines.append(f"0x{e['crc']:08x}\t{e['name']}\t{mod}\t{kind}\t{e['ns']}")
    (out / "_exports.tsv").write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
    meta["modules"] = len(recs)
    meta["exports"] = len(lines)
    (out / "_meta.json").write_text(json.dumps(meta, indent=1) + "\n", encoding="utf-8", newline="\n")
    print(json.dumps(meta), file=sys.stderr)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
