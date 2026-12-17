#!/usr/bin/env python3
"""Writes ground truth for tests/real_index.rs from kmod itself (standard library only).

Run it inside the Linux system that owns the kernel directory (WSL for the Windows author):

    python3 tools/real_truth_index.py /lib/modules/<release> <out-dir-outside-the-repo> [--cli-sample N]

Nothing is written under the kernel directory. Lookups go through libkmod (the library `modprobe -R` calls,
`kmod_module_new_from_lookup`) with an empty configuration, one scratch copy of each index so a lookup cannot
be answered by another index, and a sample of the same queries is repeated through `modprobe -R` itself.

Output files (tab separated, one record per line):
    meta.txt            versions and counts
    alias.tsv           kind, query, status (ok|inval), module names in kmod's order
    symbols.tsv         the same for modules.symbols.bin
    builtin_alias.tsv   the same for modules.builtin.alias.bin
    dep.tsv             name, status (ok|none), module path, dependency paths in kmod's raw order (the reverse of
                        the modules.dep line, because libkmod prepends)
    builtin.tsv         name, 1 if kmod reports the module built in, else 0
    builtin_info.tsv    module, then key=value strings kmod returns (libkmod-builtin.c), or `-` if not built in
    cli_check.txt       differences between libkmod and the modprobe command line (empty when none)
"""

from __future__ import annotations

import ctypes
import fnmatch
import os
import random
import re
import shutil
import subprocess
import sys

SEED = 20261216
STAR = ["", "0", "Zz9_"]


def read(path):
    with open(path, "rb") as f:
        return f.read()


class Kmod:
    def __init__(self, dirname):
        lib = ctypes.CDLL("libkmod.so.2")
        vp = ctypes.c_void_p
        lib.kmod_new.restype = vp
        lib.kmod_new.argtypes = [ctypes.c_char_p, vp]
        lib.kmod_load_resources.argtypes = [vp]
        lib.kmod_module_new_from_lookup.argtypes = [vp, ctypes.c_char_p, ctypes.POINTER(vp)]
        lib.kmod_module_new_from_name.argtypes = [vp, ctypes.c_char_p, ctypes.POINTER(vp)]
        lib.kmod_module_new_from_name_lookup.argtypes = [vp, ctypes.c_char_p, ctypes.POINTER(vp)]
        lib.kmod_list_next.restype = vp
        lib.kmod_list_next.argtypes = [vp, vp]
        lib.kmod_module_get_module.restype = vp
        lib.kmod_module_get_module.argtypes = [vp]
        lib.kmod_module_get_name.restype = ctypes.c_char_p
        lib.kmod_module_get_name.argtypes = [vp]
        lib.kmod_module_get_path.restype = ctypes.c_char_p
        lib.kmod_module_get_path.argtypes = [vp]
        lib.kmod_module_get_dependencies.restype = vp
        lib.kmod_module_get_dependencies.argtypes = [vp]
        lib.kmod_module_get_initstate.argtypes = [vp]
        lib.kmod_module_get_info.argtypes = [vp, ctypes.POINTER(vp)]
        lib.kmod_module_info_get_key.restype = ctypes.c_char_p
        lib.kmod_module_info_get_key.argtypes = [vp]
        lib.kmod_module_info_get_value.restype = ctypes.c_char_p
        lib.kmod_module_info_get_value.argtypes = [vp]
        lib.kmod_module_info_free_list.argtypes = [vp]
        lib.kmod_module_unref.argtypes = [vp]
        lib.kmod_module_unref_list.argtypes = [vp]
        self.lib = lib
        self.dirname = dirname
        empty = (ctypes.c_char_p * 1)(None)
        self._keep = empty
        self.ctx = lib.kmod_new(dirname.encode(), ctypes.cast(empty, vp))
        if not self.ctx:
            raise SystemExit("kmod_new failed for " + dirname)
        if lib.kmod_load_resources(self.ctx) != 0:
            raise SystemExit("kmod_load_resources failed for " + dirname)

    def _walk(self, head):
        out = []
        cur = head
        while cur:
            out.append(cur)
            cur = self.lib.kmod_list_next(head, cur)
        return out

    def lookup(self, alias):
        """('ok', [names]) or ('inval', [])."""
        lst = ctypes.c_void_p()
        err = self.lib.kmod_module_new_from_lookup(self.ctx, alias.encode(), ctypes.byref(lst))
        if err < 0:
            return "inval", []
        names = []
        for node in self._walk(lst.value):
            mod = self.lib.kmod_module_get_module(node)
            names.append(self.lib.kmod_module_get_name(mod).decode())
            self.lib.kmod_module_unref(mod)
        if lst.value:
            self.lib.kmod_module_unref_list(lst)
        return "ok", names

    def deps(self, name):
        mod = ctypes.c_void_p()
        if self.lib.kmod_module_new_from_name(self.ctx, name.encode(), ctypes.byref(mod)) < 0:
            return None
        head = self.lib.kmod_module_get_dependencies(mod)
        paths = []
        for node in self._walk(head):
            m = self.lib.kmod_module_get_module(node)
            paths.append(self.lib.kmod_module_get_path(m).decode())
            self.lib.kmod_module_unref(m)
        own = self.lib.kmod_module_get_path(mod)
        if head:
            self.lib.kmod_module_unref_list(ctypes.c_void_p(head))
        self.lib.kmod_module_unref(mod)
        return (own.decode() if own else None), paths

    def builtin(self, name):
        mod = ctypes.c_void_p()
        err = self.lib.kmod_module_new_from_name_lookup(self.ctx, name.encode(), ctypes.byref(mod))
        if err < 0 or not mod.value:
            return False
        hit = self.lib.kmod_module_get_initstate(mod) == 0
        self.lib.kmod_module_unref(mod)
        return hit

    def info(self, name):
        mod = ctypes.c_void_p()
        if self.lib.kmod_module_new_from_name(self.ctx, name.encode(), ctypes.byref(mod)) < 0:
            return None
        lst = ctypes.c_void_p()
        err = self.lib.kmod_module_get_info(mod, ctypes.byref(lst))
        out = None
        if err >= 0:
            out = []
            for node in self._walk(lst.value):
                k = self.lib.kmod_module_info_get_key(node).decode()
                v = self.lib.kmod_module_info_get_value(node).decode()
                out.append(k + "=" + v)
            if lst.value:
                self.lib.kmod_module_info_free_list(lst)
        self.lib.kmod_module_unref(mod)
        return out


def instantiate(pattern, mode):
    """A concrete key the shell pattern matches (python's fnmatch checks bracket sets)."""
    out = []
    i = 0
    n = len(pattern)
    while i < n:
        c = pattern[i]
        if c == "\\" and i + 1 < n:
            out.append(pattern[i + 1] if mode < 3 else pattern[i : i + 2])
            i += 2
        elif c == "*":
            out.append(STAR[mode % 3])
            i += 1
        elif c == "?":
            out.append("0" if mode % 2 == 0 else "x")
            i += 1
        elif c == "[":
            j = i + 1
            if j < n and pattern[j] in "!^":
                j += 1
            if j < n and pattern[j] == "]":
                j += 1
            while j < n and pattern[j] != "]":
                j += 2 if pattern[j] == "\\" else 1
            if j >= n:
                out.append("[")
                i += 1
                continue
            body = pattern[i : j + 1]
            cands = [ch for ch in map(chr, range(33, 127)) if ch not in "-" and fnmatch.fnmatchcase(ch, body)]
            out.append(cands[0] if mode % 2 == 0 or not cands else cands[-1])
            i = j + 1
        else:
            out.append(c)
            i += 1
    return "".join(out)


HEX = "0123456789ABCDEF"


def mutate(rng, q):
    kind = rng.randrange(6)
    if kind == 0:
        runs = list(re.finditer(r"(?<=[a-z])[0-9A-Fa-f]{2,8}", q))
        for m in rng.sample(runs, min(len(runs), 2)):
            repl = "".join(rng.choice(HEX) for _ in m.group())
            q = q[: m.start()] + repl + q[m.end() :]
        return q
    if kind == 1 and q:
        k = rng.randrange(len(q))
        return q[:k] + rng.choice("0123456789abcdefxyz:_") + q[k + 1 :]
    if kind == 2 and q:
        return q[: rng.randrange(1, len(q) + 1)]
    if kind == 3:
        return q + rng.choice(["0", "x", "*", "?", "-", "_1", ":"])
    if kind == 4 and q:
        k = rng.randrange(len(q))
        return q[:k] + q[k + 1 :]
    return rng.choice(["pci:", "usb:", "of:", "acpi:", "crypto-", "fs-", "net-pf-", "symbol:", ""]) + "".join(
        rng.choice("0123456789abcdefABCDEF_:-") for _ in range(rng.randrange(1, 40))
    )


ODD = ["", "a", "*", "?", "[", "]", "a[b", "a]b", "[a]", "pci:v*", "usb:v1D6Bp*", "pci:v00008086d*sv*sd*bc*sc*i*", "\\", "a\\", "[!a]"]


def esc(s):
    """Backslash, newline and tab escaped, so a modinfo value with a line break stays on one record."""
    return s.replace("\\", "\\\\").replace("\n", "\\n").replace("\t", "\\t")


def write_tsv(path, rows):
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        for r in rows:
            f.write("\t".join(r) + "\n")


def queries_for(rng, patterns, n_rand, extra_prefix=""):
    seen = {}
    for p in patterns:
        for mode in range(4):
            q = instantiate(p, mode)
            seen.setdefault(q, "inst")
    base = list(seen)
    for q in ODD:
        seen.setdefault(extra_prefix + q, "odd")
    tries = 0
    while n_rand > 0 and base and tries < n_rand * 20:
        tries += 1
        q = mutate(rng, rng.choice(base))
        if extra_prefix and not q.startswith(extra_prefix) and rng.random() < 0.8:
            q = extra_prefix + q
        if q not in seen and "\t" not in q and "\n" not in q:
            seen[q] = "rand"
            n_rand -= 1
    return [(k, q) for q, k in seen.items() if "\t" not in q and "\n" not in q]


def run_index(km, name, qs, outdir):
    rows = []
    for kind, q in qs:
        status, names = km.lookup(q)
        rows.append([kind, q, status] + names)
    write_tsv(os.path.join(outdir, name), rows)
    return rows


def main():
    args = sys.argv[1:]
    cli_n = 300
    if "--cli-sample" in args:
        k = args.index("--cli-sample")
        cli_n = int(args[k + 1])
        del args[k : k + 2]
    kdir, out = args
    kdir = os.path.abspath(kdir)
    release = os.path.basename(kdir)
    out = os.path.abspath(out)
    os.makedirs(out, exist_ok=True)
    rng = random.Random(SEED)

    scratch = os.path.join(out, "ctx")
    shutil.rmtree(scratch, ignore_errors=True)
    # kmod_load_resources wants every index; the ones not under test are the 12-byte index with no keys.
    empty = bytes.fromhex("b007f457") + (0x00020001).to_bytes(4, "big") + (12).to_bytes(4, "big")
    every = ("modules.dep.bin", "modules.alias.bin", "modules.symbols.bin", "modules.builtin.alias.bin", "modules.builtin.bin")
    for idx in every[1:]:
        d = os.path.join(scratch, idx)
        os.makedirs(d)
        for other in every:
            with open(os.path.join(d, other), "wb") as f:
                f.write(read(os.path.join(kdir, idx)) if other == idx else empty)
    cfgdir = os.path.join(out, "emptycfg")
    os.makedirs(cfgdir, exist_ok=True)

    alias_text = read(os.path.join(kdir, "modules.alias")).decode()
    aliases = [l.split(" ", 1)[1].rsplit(" ", 1)[0] for l in alias_text.splitlines() if l.startswith("alias ")]
    syms_text = read(os.path.join(kdir, "modules.symbols")).decode()
    syms = [l.split(" ", 2)[1] for l in syms_text.splitlines() if l.startswith("alias ")]
    modinfo = read(os.path.join(kdir, "modules.builtin.modinfo")).split(b"\0")
    balias = []
    for s in modinfo:
        m = re.match(rb"([^.=]+)\.alias=(.*)", s, re.S)
        if m:
            balias.append(m.group(2).decode())
    bnames = sorted({re.sub(r"[^/]*/", "", l).split(".")[0].replace("-", "_") for l in read(os.path.join(kdir, "modules.builtin")).decode().splitlines() if l})
    dep_lines = [l for l in read(os.path.join(kdir, "modules.dep")).decode().splitlines() if l]

    full = Kmod(kdir)
    alias_km = Kmod(os.path.join(scratch, "modules.alias.bin"))
    sym_km = Kmod(os.path.join(scratch, "modules.symbols.bin"))
    balias_km = Kmod(os.path.join(scratch, "modules.builtin.alias.bin"))
    bin_km = Kmod(os.path.join(scratch, "modules.builtin.bin"))

    a_rows = run_index(alias_km, "alias.tsv", queries_for(rng, aliases, 25000), out)
    s_rows = run_index(sym_km, "symbols.tsv", queries_for(rng, syms, 6000, "symbol:"), out)
    b_rows = run_index(balias_km, "builtin_alias.tsv", queries_for(rng, balias, 3000), out)

    # dep: every module name in modules.dep plus names that are not there
    names = []
    for l in dep_lines:
        path = l.split(":", 1)[0]
        names.append(re.sub(r"[^/]*/", "", path).split(".")[0].replace("-", "_"))
    dep_rows = []
    for nme in sorted(set(names)) + ["", "nosuchmodule", "ext4", "chacha", "libchacha_x"]:
        r = full.deps(nme) if nme else None
        if r is None or r[0] is None:
            dep_rows.append([nme, "none"])
        else:
            pre = kdir + "/"
            strip = lambda p: p[len(pre) :] if p.startswith(pre) else p
            dep_rows.append([nme, "ok", strip(r[0])] + [strip(p) for p in r[1]])
    write_tsv(os.path.join(out, "dep.tsv"), dep_rows)

    # builtin.bin
    probe = sorted(set(bnames)) + ["nosuchmodule", "ext4_x", "kvm", "chacha_x86_64"] + [mutate(rng, n) for n in bnames[:100]]
    probe = [p for p in dict.fromkeys(probe) if p and "\t" not in p]
    write_tsv(os.path.join(out, "builtin.tsv"), [[p, "1" if bin_km.builtin(p) else "0"] for p in probe])

    # builtin modinfo through kmod
    mods = []
    for s in modinfo:
        m = re.match(rb"([^.=]+)\.", s)
        if m and m.group(1).decode() not in mods:
            mods.append(m.group(1).decode())
    info_rows = []
    for mname in mods:
        res = full.info(mname) if full.builtin(mname) else None
        info_rows.append([mname] + ([esc(x) for x in res] if res is not None else ["-"]))
    write_tsv(os.path.join(out, "builtin_info.tsv"), info_rows)

    # modprobe command line against libkmod on the real directory
    diffs = []
    pool = [(r[1], r[3:]) for r in a_rows if r[0] != "odd"] + [(r[1], r[3:]) for r in s_rows] + [(r[1], r[3:]) for r in b_rows]
    sample = rng.sample(pool, min(cli_n, len(pool)))
    for q, _ in sample:
        status, want = full.lookup(q)
        cp = subprocess.run(
            ["modprobe", "-S", release, "-C", cfgdir, "-R", q], capture_output=True, text=True
        )
        got = cp.stdout.split("\n")[:-1] if cp.returncode == 0 else []
        if status == "ok" and got != want or status == "inval" and cp.returncode == 0 and got:
            diffs.append("R %r libkmod=%r modprobe=%r" % (q, want, got))
    dsample = rng.sample(dep_rows, min(cli_n, len(dep_rows)))
    for r in dsample:
        if r[1] != "ok":
            continue
        cp = subprocess.run(["modprobe", "-S", release, "-C", cfgdir, "--show-depends", r[0]], capture_output=True, text=True)
        got = [l.split(" ", 1)[1].strip()[len(kdir) + 1 :] for l in cp.stdout.splitlines() if l.startswith("insmod ")]
        want = list(r[3:]) + [r[2]]
        # show-depends also lists soft dependencies (modules.softdep), so the hard ones must be a subsequence
        it = iter(got)
        if not all(w in it for w in want):
            diffs.append("D %s kmod-order=%r show-depends=%r" % (r[0], want, got))
    with open(os.path.join(out, "cli_check.txt"), "w") as f:
        f.write("\n".join(diffs) + ("\n" if diffs else ""))

    ver = subprocess.run(["modprobe", "-V"], capture_output=True, text=True).stdout.strip().splitlines()[0]
    with open(os.path.join(out, "meta.txt"), "w") as f:
        f.write("release\t%s\nkmod\t%s\naliases\t%d\nsymbols\t%d\nbuiltin_alias_values\t%d\nbuiltin_names\t%d\ndep_lines\t%d\n" % (release, ver, len(aliases), len(syms), len(balias), len(bnames), len(dep_lines)))
        f.write("alias_queries\t%d\nsymbol_queries\t%d\nbuiltin_alias_queries\t%d\ncli_sample\t%d\ncli_diffs\t%d\n" % (len(a_rows), len(s_rows), len(b_rows), len(sample), len(diffs)))
    print(open(os.path.join(out, "meta.txt")).read())
    if diffs:
        print("modprobe disagrees with libkmod: see cli_check.txt")


if __name__ == "__main__":
    main()
