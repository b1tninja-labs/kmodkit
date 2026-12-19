#!/usr/bin/env python3
"""Makes real compressed modules and ground truth for kmodkit's test (row real.compressed, input R4).

Run on a Windows machine with WSL, from anywhere:

    python tools/real_compressed_truth.py --out <directory outside the repository> [--distro archlinux] [--kernel <release>]
                                          [--sample 64] [--full]

Standard library only. Nothing is written under /lib/modules and nothing uses sudo: modules are read from the
distribution's kernel directory, compressed with the distribution's own gzip, xz and zstd inside WSL (work files in
the distribution's /tmp), and the results are written below --out. kmod's `modinfo` and `depmod` are run on every
variant; their verdict is the ground truth. kmodkit is not used to make any of it.

Settings (names are the `setting` column of `variants.tsv`):

- the options of the kernel's own module compression, read from scripts/Makefile.modinst at v6.12 and v7.3 (the two
  agree): `gzip -n -f`, `xz --check=crc32 --lzma2=dict=1MiB -f`, `zstd --rm -f -q` (settings `gzip-kernel`, `xz-kernel`,
  `zstd-kernel`);
- other levels, checks and block layouts the tools can produce (multi-block xz, multi-stream xz, multi-frame zstd,
  multi-member gzip, zstd with unknown content size, a skippable frame before or after the frame, BCJ filter);
- corruptions of the kernel setting (truncated, one flipped byte, trailing garbage, the magic alone);
- wrong suffix: a plain module named `.ko.xz` and each format under another format's suffix.

`--sample N` modules are chosen by size rank (the smallest, the largest and a spread between), and get every setting
that is not too slow for their size. `--full` also gives all modules of the kernel the three kernel settings.

Outputs in --out: `variants/<setting>/<module path with / as __>.ko<suffix>`, `variants.tsv` (one row per variant:
see COLUMNS) and `_meta.json` (tool versions, counts, the depmod comparison).
"""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
from pathlib import Path

COLUMNS = [
    "variant",  # path below --out
    "module",  # path of the original below the kernel's `kernel/` directory
    "setting",
    "magic",  # gzip | xz | zstd | none, from the leading bytes, as libkmod-file.c tests them
    "suffix",  # gzip | xz | zstd | none, from the file name
    "plain_sha256",
    "plain_size",
    "size",
    "kmod_rc",  # exit status of `modinfo -0 <variant>`
    "kmod_modinfo_equal",  # 1 when kmod's modinfo of the variant equals its modinfo of the original; 0; - when kmod failed
    "note",
]

# Runs inside the distribution (python3 there) and prints one JSON object per line.
HELPER = r'''
import hashlib, json, os, shutil, subprocess, sys, tempfile
from concurrent.futures import ThreadPoolExecutor

cfg = json.loads(sys.argv[1])
moddir, out, sample_n, full = cfg["moddir"], cfg["out"], cfg["sample"], cfg["full"]
HEAVY = 1 << 20  # modules above this skip the slow settings (xz -9e, zstd -19 and -22)
SUFFIX = {"gzip": ".gz", "xz": ".xz", "zstd": ".zst"}

def run(args, **kw):
    return subprocess.run(args, capture_output=True, **kw)

def magic(b):
    if b.startswith(bytes([0x28, 0xB5, 0x2F, 0xFD])):
        return "zstd"
    if b.startswith(bytes([0xFD, 0x37, 0x7A, 0x58, 0x5A, 0x00])):
        return "xz"
    if b.startswith(bytes([0x1F, 0x8B])):
        return "gzip"
    return "none"

def suffix_fmt(name):
    for f, s in SUFFIX.items():
        if name.endswith(s):
            return f
    return "none"

def modinfo(path):
    p = run(["modinfo", "-0", path])
    if p.returncode != 0:
        return p.returncode, None
    # drop the "filename:" field, which names the path
    return 0, hashlib.sha256(p.stdout.split(b"\0", 1)[1]).hexdigest()

# --- settings: name -> (format, how). `how` is a function (workdir, srcname) -> bytes ----------------------------

def tool(args, work, src, dst_suffix):
    """Runs `args + [src]` in `work`; the tool writes src+dst_suffix (and removes src unless told otherwise)."""
    p = run(args + [src], cwd=work)
    if p.returncode != 0:
        raise RuntimeError(f"{args}: {p.stderr.decode(errors='replace')}")
    with open(os.path.join(work, src + dst_suffix), "rb") as f:
        return f.read()

def piped(args, data, work):
    p = run(args, input=data, cwd=work)
    if p.returncode != 0:
        raise RuntimeError(f"{args}: {p.stderr.decode(errors='replace')}")
    return p.stdout

def halves(data):
    h = len(data) // 2
    return data[:h], data[h:]

def single(fmt, args, suffix):
    def how(work, src, data):
        return tool(args, work, src, suffix)
    return (fmt, how)

def concat(fmt, args, from_files=True):
    """Compresses the two halves separately and joins them: gzip members, xz streams or zstd frames."""
    def how(work, src, data):
        out = b""
        for i, part in enumerate(halves(data)):
            if from_files:
                path = os.path.join(work, f"part{i}")
                with open(path, "wb") as f:
                    f.write(part)
                out += piped(args + [path], b"", work)
            else:
                out += piped(args, part, work)
        return out
    return (fmt, how)

def zstd_skippable(where):
    def how(work, src, data):
        skip = bytes([0x50, 0x2A, 0x4D, 0x18]) + (8).to_bytes(4, "little") + b"kmodkit!"
        z = tool(["zstd", "--rm", "-f", "-q"], work, src, ".zst")
        return skip + z if where == "before" else z + skip
    return ("zstd", how)

def zstd_pipe(level_args):
    def how(work, src, data):
        return piped(["zstd", "-q", "-c"] + level_args, data, work)
    return ("zstd", how)

def lzma_alone(work, src, data):
    return piped(["xz", "--format=lzma", "-c"], data, work)

def gzip_cat_junk(work, src, data):
    return tool(["gzip", "-n", "-f"], work, src, ".gz") + b"\0\0\0\0"

K_XZ = ["xz", "--check=crc32", "--lzma2=dict=1MiB", "-f"]
SETTINGS = {
    # the kernel's own options (scripts/Makefile.modinst, v6.12 and v7.3)
    "gzip-kernel": (single("gzip", ["gzip", "-n", "-f"], ".gz"), False),
    "xz-kernel": (single("xz", K_XZ, ".xz"), False),
    "zstd-kernel": (single("zstd", ["zstd", "--rm", "-f", "-q"], ".zst"), False),
    # gzip
    "gzip-1": (single("gzip", ["gzip", "-n", "-1", "-f"], ".gz"), False),
    "gzip-9": (single("gzip", ["gzip", "-n", "-9", "-f"], ".gz"), False),
    "gzip-name": (single("gzip", ["gzip", "-f"], ".gz"), False),  # header carries file name and mtime (FNAME)
    "gzip-two-members": (concat("gzip", ["gzip", "-n", "-c"]), False),
    # xz
    "xz-default": (single("xz", ["xz", "-f"], ".xz"), False),  # CRC64
    "xz-0": (single("xz", ["xz", "-0", "--check=crc32", "-f"], ".xz"), False),
    "xz-9e": (single("xz", ["xz", "-9e", "--check=crc32", "-f"], ".xz"), True),
    "xz-sha256": (single("xz", ["xz", "--check=sha256", "-f"], ".xz"), False),
    "xz-nocheck": (single("xz", ["xz", "--check=none", "-f"], ".xz"), False),
    "xz-blocks-4k": (single("xz", K_XZ + ["--block-size=4096"], ".xz"), False),
    "xz-mt-blocks": (single("xz", ["xz", "-T2", "--block-size=65536", "--check=crc32", "-f"], ".xz"), False),
    "xz-two-streams": (concat("xz", ["xz", "--check=crc32", "-c"]), False),
    "xz-bcj-x86": (single("xz", ["xz", "--x86", "--lzma2=dict=1MiB", "--check=crc32", "-f"], ".xz"), False),
    # zstd
    "zstd-1": (single("zstd", ["zstd", "-1", "--rm", "-f", "-q"], ".zst"), False),
    "zstd-19": (single("zstd", ["zstd", "-19", "--rm", "-f", "-q"], ".zst"), True),
    "zstd-22": (single("zstd", ["zstd", "--ultra", "-22", "--rm", "-f", "-q"], ".zst"), True),
    "zstd-nocheck": (single("zstd", ["zstd", "--no-check", "--rm", "-f", "-q"], ".zst"), False),
    "zstd-T0": (single("zstd", ["zstd", "-T0", "--rm", "-f", "-q"], ".zst"), False),
    "zstd-long": (single("zstd", ["zstd", "--long=27", "--rm", "-f", "-q"], ".zst"), False),
    "zstd-stdin": (zstd_pipe([]), False),  # a pipe: the frame does not state the content size
    "zstd-two-frames": (concat("zstd", ["zstd", "-q", "-c"]), False),  # each frame states its content size
    "zstd-two-frames-pipe": (concat("zstd", ["zstd", "-q", "-c"], from_files=False), False),  # neither does
    "zstd-trailing-skippable": (zstd_skippable("after"), False),
    "zstd-leading-skippable": (zstd_skippable("before"), False),
}
# formats of the settings that are not a valid stream of their own format
SETTINGS["lzma-alone"] = (("xz", lzma_alone), False)  # `xz --format=lzma`, named .ko.xz
SETTINGS["gzip-trailing-zeros"] = (("gzip", gzip_cat_junk), False)

CORRUPT = ["trunc-half", "trunc-1", "flip-mid", "trailing-garbage", "magic-only", "empty"]

def corrupt(kind, b):
    if kind == "trunc-half":
        return b[: len(b) // 2]
    if kind == "trunc-1":
        return b[:-1]
    if kind == "flip-mid":
        c = bytearray(b)
        c[len(c) // 2] ^= 0xFF
        return bytes(c)
    if kind == "trailing-garbage":
        return b + b"JUNKJUNK"
    if kind == "magic-only":
        return b[:6]
    if kind == "empty":
        return b""

def pick(entries):
    """Sample by size rank: the smallest, the largest 6, and a spread between; deterministic."""
    entries = sorted(entries, key=lambda e: (e[0], e[1]))
    n = len(entries)
    want = {0, n - 1}
    want.update(range(max(0, n - 6), n))
    k = max(sample_n - len(want), 0)
    for i in range(k):
        want.add(round(i * (n - 1) / max(k - 1, 1)))
    # fill up to sample_n when rounding collided
    i = 0
    while len(want) < min(sample_n, n):
        want.add((i * 7919) % n)
        i += 1
    return [entries[i] for i in sorted(want)]

def listing():
    res = []
    for dp, dn, fn in os.walk(moddir):
        for f in fn:
            if f.endswith(".ko"):
                p = os.path.join(dp, f)
                res.append((os.path.getsize(p), os.path.relpath(p, moddir).replace(os.sep, "/")))
    return res

def emit(rec):
    sys.stdout.write(json.dumps(rec) + "\n")
    sys.stdout.flush()

def store(rel, setting, name_suffix, blob, plain, plain_info, note=""):
    vname = f"variants/{setting}/{rel.replace('/', '__')}{name_suffix}"
    path = os.path.join(out, vname)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "wb") as f:
        f.write(blob)
    rc, h = modinfo(path)
    equal = "-" if rc != 0 else ("1" if h == plain_info else "0")
    return {
        "variant": vname, "module": rel, "setting": setting, "magic": magic(blob),
        "suffix": suffix_fmt(vname), "plain_sha256": hashlib.sha256(plain).hexdigest(), "plain_size": len(plain),
        "size": len(blob), "kmod_rc": rc, "kmod_modinfo_equal": equal, "note": note,
    }

def annotate(fmt, blob, work):
    """xz stream and block counts, zstd frame header facts, as the distribution's tools report them."""
    p = os.path.join(work, "n.bin")
    with open(p, "wb") as f:
        f.write(blob)
    if fmt == "xz" and magic(blob) == "xz":
        r = run(["xz", "--robot", "--list", p])
        for line in r.stdout.decode().splitlines():
            if line.startswith("totals\t"):
                t = line.split("\t")
                return f"xz streams={t[1]} blocks={t[2]} check={t[6]}"
    if fmt == "zstd" and magic(blob) == "zstd":
        fhd = blob[4]
        has_fcs = (fhd >> 6) != 0 or ((fhd >> 5) & 1) != 0
        r = run(["zstd", "-l", p])
        frames = ""
        for line in r.stdout.decode().splitlines()[1:2]:
            parts = line.split()
            if parts:
                frames = f" frames={parts[0]} skips={parts[1]}"
        return f"zstd content_size_in_header={int(has_fcs)}{frames}"
    return ""

def job(item):
    size, rel, heavy_ok, with_corrupt, with_wrong, all_settings = item
    recs = []
    work = tempfile.mkdtemp(prefix="kkc-")
    try:
        with open(os.path.join(moddir, rel), "rb") as f:
            plain = f.read()
        rc, plain_info = modinfo(os.path.join(moddir, rel))
        base = "m.ko"
        names = list(SETTINGS) if all_settings else ["gzip-kernel", "xz-kernel", "zstd-kernel"]
        blobs = {}
        for s in names:
            (fmt, how), heavy = SETTINGS[s]
            if heavy and size > HEAVY:
                continue
            for old in os.listdir(work):
                os.unlink(os.path.join(work, old))
            with open(os.path.join(work, base), "wb") as f:
                f.write(plain)
            blob = how(work, base, plain)
            blobs[s] = blob
            sfx = SUFFIX[fmt]
            recs.append(store(rel, s, sfx, blob, plain, plain_info, annotate(fmt, blob, work)))
        if with_corrupt:
            for s, f in (("gzip-kernel", "gzip"), ("xz-kernel", "xz"), ("zstd-kernel", "zstd")):
                for kind in CORRUPT:
                    recs.append(store(rel, f"corrupt-{f}-{kind}", SUFFIX[f], corrupt(kind, blobs[s]), plain, plain_info, kind))
        if with_wrong:
            recs.append(store(rel, "plain-as-xz", ".xz", plain, plain, plain_info, "plain ELF named .ko.xz"))
            recs.append(store(rel, "plain-as-gz", ".gz", plain, plain, plain_info, "plain ELF named .ko.gz"))
            recs.append(store(rel, "plain-as-zst", ".zst", plain, plain, plain_info, "plain ELF named .ko.zst"))
            recs.append(store(rel, "gzip-as-xz", ".xz", blobs["gzip-kernel"], plain, plain_info, "gzip bytes named .ko.xz"))
            recs.append(store(rel, "xz-as-zst", ".zst", blobs["xz-kernel"], plain, plain_info, "xz bytes named .ko.zst"))
            recs.append(store(rel, "zstd-as-gz", ".gz", blobs["zstd-kernel"], plain, plain_info, "zstd bytes named .ko.gz"))
        return recs
    finally:
        shutil.rmtree(work, ignore_errors=True)

def depmod_check(sample):
    """depmod over a scratch tree of the kernel-setting variants against the same tree of plain modules."""
    release = cfg["release"]
    res = {}
    root = tempfile.mkdtemp(prefix="kkd-")
    try:
        trees = {"plain": ("", None)}
        for f in ("gzip", "xz", "zstd"):
            trees[f] = (SUFFIX[f], f"{f}-kernel")
        texts = {}
        for name, (sfx, setting) in trees.items():
            base = os.path.join(root, name, "lib", "modules", release)
            for size, rel in sample:
                dst = os.path.join(base, "kernel", rel + sfx)
                os.makedirs(os.path.dirname(dst), exist_ok=True)
                if setting is None:
                    shutil.copyfile(os.path.join(moddir, rel), dst)
                else:
                    src = os.path.join(out, f"variants/{setting}/{rel.replace('/', '__')}{sfx}")
                    shutil.copyfile(src, dst)
            p = run(["depmod", "-b", os.path.join(root, name), release])
            texts[name] = {}
            for fn in ("modules.dep", "modules.alias", "modules.symbols", "modules.softdep", "modules.devname"):
                path = os.path.join(base, fn)
                t = open(path, encoding="utf-8", errors="replace").read() if os.path.exists(path) else ""
                texts[name][fn] = t
            res[name + "_rc"] = p.returncode
        for f in ("gzip", "xz", "zstd"):
            sfx = SUFFIX[f]
            same = {}
            for fn, plain_t in texts["plain"].items():
                same[fn] = texts[f][fn].replace(".ko" + sfx, ".ko") == plain_t
            res[f + "_same"] = same
        res["dep_lines"] = len(texts["plain"]["modules.dep"].splitlines())
        res["alias_lines"] = len(texts["plain"]["modules.alias"].splitlines())
    finally:
        shutil.rmtree(root, ignore_errors=True)
    return res

all_mods = listing()
sample = pick(all_mods)
sample_set = {r for _, r in sample}
corrupt_set = {r for _, r in sample[:: max(len(sample) // 12, 1)]}
items = []
for size, rel in (all_mods if full else sample):
    is_s = rel in sample_set
    items.append((size, rel, True, is_s and rel in corrupt_set, is_s and rel in corrupt_set, is_s))
count = 0
with ThreadPoolExecutor(max_workers=4) as ex:
    for recs in ex.map(job, items):
        for r in recs:
            emit(r)
            count += 1
emit({"depmod": depmod_check(sample), "sample": [r for _, r in sample], "sample_sizes": [s for s, _ in sample], "variants": count})
'''


def wsl(distro: str, *args: str) -> bytes:
    cmd = ["wsl", "-d", distro, "-e", *args]
    return subprocess.run(cmd, capture_output=True, check=True).stdout


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--out", required=True, help="output directory; must be outside the repository")
    ap.add_argument("--distro", default="archlinux")
    ap.add_argument("--kernel", help="release under /lib/modules (default: uname -r of the distribution)")
    ap.add_argument("--sample", type=int, default=64, help="modules that get every setting (at least 60 advised)")
    ap.add_argument("--full", action="store_true", help="also give every module the three kernel settings")
    a = ap.parse_args()
    out = Path(a.out).resolve()
    repo = Path(__file__).resolve().parent.parent
    if repo == out or repo in out.parents:
        print("refusing to write inside the repository", file=sys.stderr)
        return 2
    out.mkdir(parents=True, exist_ok=True)
    kernel = a.kernel or wsl(a.distro, "uname", "-r").decode().strip()
    out_wsl = wsl(a.distro, "wslpath", "-u", str(out)).decode().strip()

    def first_line(*cmd: str) -> str:
        return wsl(a.distro, "sh", "-c", cmd[0]).decode(errors="replace").strip().splitlines()[0]

    meta = {
        "kernel": kernel,
        "gzip": first_line("gzip --version 2>&1 | head -1"),
        "xz": first_line("xz --version 2>&1 | head -1"),
        "zstd": first_line("zstd --version 2>&1 | head -1"),
        "modinfo": first_line("modinfo -V"),
        "depmod": first_line("depmod --version"),
        "python3_in_distro": first_line("python3 --version"),
        "makefile_modinst_cmds": {
            "gzip": "$(KGZIP) -n -f $<",
            "xz": "$(XZ) --check=crc32 --lzma2=dict=1MiB -f $<",
            "zstd": "$(ZSTD) --rm -f -q $<",
        },
    }
    cfg = {
        "moddir": f"/lib/modules/{kernel}/kernel",
        "release": kernel,
        "out": out_wsl,
        "sample": a.sample,
        "full": a.full,
    }
    print(f"making variants from {cfg['moddir']} into {out} ...", file=sys.stderr)
    p = subprocess.Popen(
        ["wsl", "-d", a.distro, "-e", "python3", "-c", HELPER, json.dumps(cfg)],
        stdout=subprocess.PIPE,
    )
    assert p.stdout is not None
    rows = []
    tail = {}
    for line in p.stdout:
        rec = json.loads(line)
        if "depmod" in rec:
            tail = rec
            continue
        rows.append("\t".join(str(rec[c]) for c in COLUMNS))
        if len(rows) % 200 == 0:
            print(f"  {len(rows)} variants", file=sys.stderr)
    if p.wait() != 0:
        print("helper failed", file=sys.stderr)
        return 1
    (out / "variants.tsv").write_text("\n".join(["\t".join(COLUMNS), *rows]) + "\n", encoding="utf-8", newline="\n")
    meta.update(tail)
    meta["variants"] = len(rows)
    (out / "_meta.json").write_text(json.dumps(meta, indent=1) + "\n", encoding="utf-8", newline="\n")
    print(json.dumps({k: v for k, v in meta.items() if k not in ("sample", "sample_sizes")}), file=sys.stderr)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
