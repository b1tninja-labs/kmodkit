#!/usr/bin/env python3
"""Run the built `kmodkit` binary over every module of a real kernel and check what it prints and returns.

Usage (run where kmod and binutils live, e.g. inside WSL; read-only on the module tree; Python standard library):

    python3 tools/real_cli_check.py --kmodkit BIN --kernel KERNEL_DIR --out OUT_DIR [--jobs N]

`BIN` is a built `kmodkit` executable for the machine this runs on. `OUT_DIR` must be outside the repository (the script
refuses otherwise); it receives `Module.symvers` (built here from the modules' own `__ksymtab*`/`__kcrctab*` through
`readelf`, in the format current modpost writes: crc, symbol, module, kind, namespace, tab separated), `report.txt`
and the first output of each failing check. Nothing real is copied into the repository.

Checks, per module, none of which uses kmodkit to make the truth:

* `kmodkit info FILE`: exit 0, empty stderr, no `warning:` line; `name`, `license`, `vermagic`, `srcversion`, `depends`,
  the alias count and the `import_ns` lines equal `modinfo -F` (kmod); `versions:` equals the number of
  `modprobe --dump-modversions` lines; `exports:` and each `export:` line (name, CRC, GPL flag, namespace) equal what
  `readelf` says; the export names and namespaces are the strings `modprobe --show-exports` lists.
* `kmodkit explain FILE Module.symvers`: stderr empty; the `not exported by this kernel:` lines are exactly the imports
  (kmod's `--dump-modversions`) absent from the table; the `disagrees about version` lines are exactly the imports whose
  table CRC differs from kmod's; exit code 1 if and only if there is one.
* a flipped CRC: for every module with an import found in the table, that symbol's CRC is changed (`^ 1`) in a copy of the
  table; `explain` must exit 1 and report exactly that symbol, with the module's CRC and the flipped one.
"""

from __future__ import annotations

import re
import subprocess
import sys
import time
from argparse import ArgumentParser
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

SEC = re.compile(r"^\s*\[\s*(\d+)\]\s+(\S+)\s+\S+\s+[0-9a-f]+\s+[0-9a-f]+\s+([0-9a-f]+)")
REL_HEAD = re.compile(r"^Relocation section '([^']+)' at offset")
REL_ROW = re.compile(r"^([0-9a-f]{16})\s+([0-9a-f]{16})\s+\S+\s+([0-9a-f]{16})\s+(.*)$")


def run(*cmd: str) -> subprocess.CompletedProcess[bytes]:
    return subprocess.run(cmd, capture_output=True, check=False)


def text(*cmd: str) -> str:
    return run(*cmd).stdout.decode("utf-8", "replace")


def kmod_lines(flag: str, path: str) -> list[str]:
    return [x for x in text("modinfo", "-F", flag, path).split("\n") if x]


def hexdump(path: str, names: list[str]) -> dict[str, bytes]:
    args = ["readelf"]
    for n in names:
        args += ["-x", n]
    cur, got = None, {}
    for line in text(*args, path).splitlines():
        m = re.match(r"^Hex dump of section '([^']+)':", line)
        if m:
            cur = m.group(1)
            got[cur] = bytearray()
        elif cur and line.startswith("  0x"):
            got[cur] += bytes.fromhex("".join(line[13:49].split()))
    return {k: bytes(v) for k, v in got.items()}


def cstr(buf: bytes, off: int) -> str:
    return buf[off : buf.index(b"\0", off)].decode("latin-1")


def binutils_exports(path: str) -> list[tuple[str, int, bool, str]]:
    """(name, crc, gpl, namespace) in table order, from readelf alone."""
    sizes = {}
    for line in text("readelf", "-SW", path).splitlines():
        m = SEC.match(line)
        if m:
            sizes[m.group(2)] = int(m.group(3), 16)
    tabs = [t for t in ("__ksymtab", "__ksymtab_gpl") if sizes.get(t)]
    if not tabs:
        return []
    dumps = hexdump(path, ["__ksymtab_strings"] + [t.replace("ksymtab", "kcrctab") for t in tabs if t.replace("ksymtab", "kcrctab") in sizes])
    strings = dumps["__ksymtab_strings"]
    rels: dict[str, dict[int, int]] = {}
    cur = None
    for line in text("readelf", "-rW", path).splitlines():
        h = REL_HEAD.match(line)
        if h:
            cur = h.group(1)[len(".rela") :] if h.group(1).startswith(".rela__ksymtab") else None
            if cur:
                rels[cur] = {}
            continue
        m = REL_ROW.match(line) if cur else None
        if m:
            am = re.search(r"([+-]) ([0-9a-f]+)$", m.group(4))
            add = (int(am.group(2), 16) * (1 if am.group(1) == "+" else -1)) if am else 0
            rels[cur][int(m.group(1), 16)] = int(m.group(3), 16) + add
    out = []
    for t in tabs:
        r = rels[t]
        crc = dumps.get(t.replace("ksymtab", "kcrctab"), b"")
        n = sizes[t] // 12
        assert sizes[t] % 12 == 0 and len(crc) == 4 * n, (path, t)
        for i in range(n):
            name = cstr(strings, r[12 * i + 4])
            ns = cstr(strings, r[12 * i + 8])
            out.append((name, int.from_bytes(crc[4 * i : 4 * i + 4], "little"), t.endswith("_gpl"), ns))
    return out


class Mod:
    def __init__(self, path: Path, kdir: Path):
        p = str(path)
        self.path, self.rel = p, path.relative_to(kdir).as_posix()
        self.kmod = {k: kmod_lines(k, p) for k in ("name", "license", "vermagic", "srcversion", "depends", "alias", "import_ns")}
        self.imports: list[tuple[str, int]] = []
        for line in text("modprobe", "--dump-modversions", p).splitlines():
            c, _, n = line.partition("\t")
            self.imports.append((n, int(c, 16)))
        self.kmod_strings = {x.split("\t", 1)[1] for x in text("modprobe", "--show-exports", p).splitlines() if "\t" in x}
        self.exports = binutils_exports(p)
        self.name = self.kmod["name"][0]


def info_check(bin_: str, m: Mod) -> tuple[list[str], float, str]:
    t0 = time.perf_counter()
    r = run(bin_, "info", m.path)
    dt = time.perf_counter() - t0
    bad = []
    out = r.stdout.decode("utf-8", "replace")
    if r.returncode != 0:
        bad.append(f"exit {r.returncode}")
    if r.stderr:
        bad.append(f"stderr {r.stderr[:80]!r}")
    kv: dict[str, str] = {}
    exp_lines, ns_lines, warns = [], [], 0
    for line in out.splitlines():
        k, _, v = line.partition(": ")
        if k == "export":
            exp_lines.append(v)
        elif k == "import_ns":
            ns_lines.append(v)
        elif k == "warning":
            warns += 1
        else:
            kv.setdefault(k, v)
    if warns:
        bad.append(f"{warns} warning lines")

    def one(tag: str, key: str) -> None:
        want = " ".join(m.kmod[key]) if key != "license" else (m.kmod[key][0] if m.kmod[key] else "")
        got = kv.get(tag, "?")
        if got != (want or "-"):
            bad.append(f"{tag}: ours {got!r}, kmod {want!r}")

    one("name", "name")
    one("license", "license")
    one("vermagic", "vermagic")
    one("srcversion", "srcversion")
    # `depends=` present but empty prints as an empty value (a list with no entries); `-` is for no `depends` tag at all
    want_dep = ",".join(m.kmod["depends"])
    if kv.get("depends") != want_dep and not (want_dep == "" and kv.get("depends") == "-"):
        bad.append(f"depends: ours {kv.get('depends')!r}, kmod {want_dep!r}")
    if kv.get("aliases") != str(len(m.kmod["alias"])):
        bad.append(f"aliases: ours {kv.get('aliases')}, kmod {len(m.kmod['alias'])}")
    if ns_lines != m.kmod["import_ns"]:
        bad.append(f"import_ns: ours {ns_lines}, kmod {m.kmod['import_ns']}")
    if kv.get("versions") != str(len(m.imports)):
        bad.append(f"versions: ours {kv.get('versions')}, kmod {len(m.imports)}")
    if kv.get("exports") != str(len(m.exports)):
        bad.append(f"exports: ours {kv.get('exports')}, readelf {len(m.exports)}")
    want_exp = sorted(
        f"{n} {c:#010x}{' GPL' if g else ''}{' ns=' + ns if ns else ''}" for (n, c, g, ns) in m.exports
    )
    if sorted(exp_lines) != want_exp:
        bad.append(f"export lines differ: {sorted(set(exp_lines) ^ set(want_exp))[:3]}")
    names = {n for (n, *_rest) in m.exports} | {ns for (*_x, ns) in m.exports if ns}
    if names != m.kmod_strings:
        bad.append(f"export names and namespaces differ from kmod strings: {sorted(names ^ m.kmod_strings)[:3]}")
    return bad, dt, out


def explain_check(bin_: str, m: Mod, symvers: Path, table: dict[str, int], flipped: str | None = None) -> list[str]:
    r = run(bin_, "explain", m.path, str(symvers))
    out = r.stdout.decode("utf-8", "replace")
    bad = []
    if r.stderr:
        bad.append(f"stderr {r.stderr[:80]!r}")
    not_exp = sorted(x[len("not exported by this kernel: ") :] for x in out.splitlines() if x.startswith("not exported"))
    dis = sorted(x for x in out.splitlines() if x.startswith("disagrees"))
    want_not = sorted(n for (n, _) in m.imports if n not in table)
    want_dis = sorted(
        f"disagrees about version of symbol {n}: module {c:#010x}, kernel {table[n]:#010x}"
        for (n, c) in m.imports
        if n in table and table[n] != c
    )
    if not_exp != want_not:
        bad.append(f"not-exported lines differ: {sorted(set(not_exp) ^ set(want_not))[:3]}")
    if dis != want_dis:
        bad.append(f"disagree lines differ: ours {dis[:2]}, want {want_dis[:2]}")
    want_rc = 1 if want_dis else 0
    if r.returncode != want_rc:
        bad.append(f"exit {r.returncode}, want {want_rc}")
    if not m.imports and "no version table" not in out and out.strip():
        bad.append(f"unexpected output for a module without imports: {out[:60]!r}")
    return bad


def main() -> int:
    ap = ArgumentParser()
    ap.add_argument("--kmodkit", required=True)
    ap.add_argument("--kernel", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--jobs", type=int, default=8)
    a = ap.parse_args()
    repo = Path(__file__).resolve().parent.parent
    out = Path(a.out).resolve()
    if out == repo or repo in out.parents:
        print("refusing to write inside the repository", file=sys.stderr)
        return 2
    out.mkdir(parents=True, exist_ok=True)
    kdir = Path(a.kernel)
    paths = sorted(kdir.rglob("*.ko"))
    with ThreadPoolExecutor(a.jobs) as ex:
        mods = list(ex.map(lambda p: Mod(p, kdir), paths))
    report: list[str] = [f"modules {len(mods)}"]
    problems: list[str] = []

    # info
    t0 = time.perf_counter()
    with ThreadPoolExecutor(1) as ex:  # serial: the time is the CLI's, not the scheduler's
        results = list(ex.map(lambda m: info_check(a.kmodkit, m), mods))
    wall = time.perf_counter() - t0
    for m, (bad, _dt, _o) in zip(mods, results):
        problems += [f"info {m.rel}: {b}" for b in bad]
    report.append(
        f"info: {len(mods)} runs serial, wall {wall:.2f}s, slowest {max(r[1] for r in results) * 1000:.0f} ms, "
        f"{sum(len(m.exports) for m in mods)} exports, {sum(len(m.imports) for m in mods)} imports, "
        f"{sum(1 for m in mods if m.exports)} exporting modules"
    )

    # Module.symvers from readelf
    rows = []
    for m in mods:
        for n, c, g, ns in m.exports:
            rows.append(f"{c:#010x}\t{n}\t{m.name}\t{'EXPORT_SYMBOL_GPL' if g else 'EXPORT_SYMBOL'}\t{ns}")
    symvers = out / "Module.symvers"
    symvers.write_text("\n".join(rows) + "\n", encoding="utf-8")
    table: dict[str, int] = {}
    dup = 0
    for m in mods:
        for n, c, _g, _ns in m.exports:
            if n in table:
                dup += 1
            table[n] = c
    report.append(f"Module.symvers: {len(rows)} lines, {dup} names exported twice")

    # explain
    t0 = time.perf_counter()
    with ThreadPoolExecutor(1) as ex:
        res = list(ex.map(lambda m: explain_check(a.kmodkit, m, symvers, table), mods))
    wall = time.perf_counter() - t0
    for m, bad in zip(mods, res):
        problems += [f"explain {m.rel}: {b}" for b in bad]
    in_table = sum(1 for m in mods for (n, _) in m.imports if n in table)
    report.append(
        f"explain: {len(mods)} runs serial, wall {wall:.2f}s, imports found in the table {in_table}, "
        f"imports not in it {sum(len(m.imports) for m in mods) - in_table}"
    )

    # flipped CRC
    flips = 0
    flipped_file = out / "Module.symvers.flipped"
    base = rows
    for m in mods:
        pick = next(((n, c) for (n, c) in m.imports if n in table), None)
        if pick is None:
            continue
        n, c = pick
        new = []
        for line in base:
            f = line.split("\t")
            if f[1] == n:
                f[0] = f"{int(f[0], 16) ^ 1:#010x}"
            new.append("\t".join(f))
        flipped_file.write_text("\n".join(new) + "\n", encoding="utf-8")
        r = run(a.kmodkit, "explain", m.path, str(flipped_file))
        o = r.stdout.decode("utf-8", "replace")
        want = f"disagrees about version of symbol {n}: module {c:#010x}, kernel {table[n] ^ 1:#010x}"
        flips += 1
        got = [x for x in o.splitlines() if x.startswith("disagrees")]
        if r.returncode != 1 or got != [want] or r.stderr:
            problems.append(f"flip {m.rel}: exit {r.returncode}, lines {got}, want {want}, stderr {r.stderr[:60]!r}")
    report.append(f"flipped CRC: {flips} modules, each must exit 1 naming exactly the flipped symbol")
    flipped_file.unlink(missing_ok=True)

    # outside checks
    r = run(a.kmodkit, "explain", mods[0].path, str(out / "nonexistent"))
    report.append(f"missing symvers: exit {r.returncode}, stderr {r.stderr.decode()[:60]!r}")
    r = run(a.kmodkit, "info", str(out / "nonexistent.ko"))
    report.append(f"missing module: exit {r.returncode}, stderr {r.stderr.decode()[:60]!r}")
    r = run(a.kmodkit)
    report.append(f"no arguments: exit {r.returncode}")

    report.append(f"problems {len(problems)}")
    report += ["PROBLEM " + p for p in problems[:60]]
    (out / "report.txt").write_text("\n".join(report) + "\n", encoding="utf-8")
    print("\n".join(report))
    return 1 if problems else 0


sys.exit(main())
