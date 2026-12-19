#!/usr/bin/env python3
"""Makes real signed kernel modules and writes ground truth for kmodkit's row real.sig (input R3).

Run on a Windows machine with WSL, from anywhere:

    python tools/real_sig_truth.py --out <directory outside the repository> --src <directory with the fetched kernel sources>
                                   [--distro archlinux] [--kernel <release>] [--count 20]

Standard library only. Nothing is downloaded and nothing is written under /lib/modules or with sudo: the unsigned
modules of the distribution are only read, everything else happens in a scratch directory inside WSL (/tmp) and
in --out, which must not be inside the repository.

What it does, inside WSL:

1. Compiles the kernel's own `scripts/sign-file.c` (v6.12 and v7.3, fetched by hand into --src, GPL and never copied
   into the repository) against the distribution's OpenSSL, and `kernel/module_signature.c` (`mod_check_sig`, same two
   tags) with a few stub headers and a small driver of this script's own that follows `module_sig_check` in
   `kernel/module/signing.c`. The kernel function is compiled unmodified; it is what answers "would the loader accept
   this information block".
2. Makes a throwaway RSA and a throwaway EC key with a self-signed certificate, and signs a sample of the real
   modules (smallest to largest, evenly spaced by size) with several sign-file builds, keys and digests.
3. Ground truth for every signed module: the detached CMS that sign-file saved (`-p`, the `.p7s`), `openssl cms
   -verify -binary -noverify` of that CMS over exactly the unsigned module (and two negative controls: one byte less,
   one byte more), `openssl asn1parse` of the CMS (no certificates, no signed attributes, digest OID), and kmod 34.4's own
   reading of the trailer (`modinfo -F sig_id|signer|sig_key|sig_hashalgo|signature`).
4. Corrupted variants of three signed modules (flipped marker byte, wrong `sig_len`, non-zero algo, hash, signer_len,
   key_id_len and pad bytes, other `id_type`, truncated tails, a module signed twice) with the answer of the kernel's
   `mod_check_sig` (and of the same function on a copy of the block with everything but `sig_len` made valid, which
   tells a length rejection from a parameter rejection) and kmod's reading.

Expected files in --src (fetched by hand from raw.githubusercontent.com/torvalds/linux, tags v6.12 and v7.3; see
docs/real-sig.md): sign-file-<tag>.c, ssl-common-<tag>.h, modsig-<tag>.c (kernel/module_signature.c),
modsig-<tag>.h (include/linux/module_signature.h), uapi-modsig-v7.3.h (include/uapi/linux/module_signature.h).

No part of this uses kmodkit.
"""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
from pathlib import Path

HELPER = r'''
import json, os, re, shutil, subprocess, sys
from urllib.parse import quote

cfg = json.loads(sys.argv[1])
SRC, OUT, KDIR, COUNT = cfg["src"], cfg["out"], cfg["kernel_dir"], cfg["count"]
WORK = "/tmp/kmodkit-real-sig"
shutil.rmtree(WORK, ignore_errors=True)
os.makedirs(WORK)
MARK = b"~Module signature appended~\n"
TAGS = ["v6.12", "v7.3"]

def log(*a):
    print(*a, file=sys.stderr, flush=True)

def run(args, check=True, **kw):
    p = subprocess.run(args, capture_output=True, **kw)
    if check and p.returncode != 0:
        raise SystemExit("failed: %s\n%s" % (args, p.stderr.decode("utf-8", "replace")))
    return p

def q(s):
    return quote(s, safe=" ")

# ---- 1. build the kernel's sign-file and mod_check_sig ----------------------------------------------------------
for tag in TAGS:
    d = WORK + "/sf-" + tag
    os.makedirs(d + "/linux")
    shutil.copy(f"{SRC}/sign-file-{tag}.c", d + "/sign-file.c")
    shutil.copy(f"{SRC}/ssl-common-{tag}.h", d + "/ssl-common.h")
    if tag == "v7.3":
        shutil.copy(f"{SRC}/uapi-modsig-v7.3.h", d + "/linux/module_signature.h")
    run(["gcc", "-I", d, "-o", d + "/sign-file", d + "/sign-file.c", "-lcrypto"])

    # mod_check_sig, compiled unmodified, with stub headers
    k = WORK + "/kc-" + tag
    for sub in ("linux", "asm", "uapi/linux"):
        os.makedirs(k + "/" + sub)
    shutil.copy(f"{SRC}/modsig-{tag}.c", k + "/module_signature.c")
    shutil.copy(f"{SRC}/modsig-{tag}.h", k + "/linux/module_signature.h")
    if tag == "v7.3":
        shutil.copy(f"{SRC}/uapi-modsig-v7.3.h", k + "/uapi/linux/module_signature.h")
    open(k + "/linux/types.h", "w").write(
        "#include <stdint.h>\n#include <stddef.h>\n"
        "typedef uint8_t u8, __u8; typedef uint32_t __be32;\n")
    open(k + "/linux/errno.h", "w").write(
        "#include <asm-generic/errno.h>\n#ifndef ENOPKG\n#define ENOPKG 65\n#endif\n")
    open(k + "/linux/printk.h", "w").write(
        "#include <stdio.h>\n#define pr_err(...) fprintf(stderr, __VA_ARGS__)\n")
    open(k + "/asm/byteorder.h", "w").write(
        "#include <arpa/inet.h>\n#define be32_to_cpu(x) ntohl(x)\n")
    # The driver follows module_sig_check / mod_verify_sig (kernel/module/signing.c): marker only when the file is
    # longer than the marker, strip it, give mod_check_sig the length without the marker.
    open(k + "/driver.c", "w").write(r"""
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <asm-generic/errno.h>
#include <arpa/inet.h>
#include <linux/module_signature.h>
#ifdef MODULE_SIGNATURE_MARKER
#define MARKER MODULE_SIGNATURE_MARKER
#define PKCS7 MODULE_SIGNATURE_TYPE_PKCS7
#else
#define MARKER MODULE_SIG_STRING
#define PKCS7 PKEY_ID_PKCS7
#endif
int main(int argc, char **argv)
{
	FILE *f = fopen(argv[1], "rb");
	unsigned char *buf;
	size_t len, markerlen = sizeof(MARKER) - 1, modlen;
	struct module_signature ms, clean;
	int ret, san;
	if (!f) return 2;
	fseek(f, 0, SEEK_END); len = ftell(f); fseek(f, 0, SEEK_SET);
	buf = malloc(len + 1);
	if (fread(buf, 1, len, f) != len) return 2;
	if (!(len > markerlen && memcmp(buf + len - markerlen, MARKER, markerlen) == 0)) {
		printf("unsigned\n");
		return 0;
	}
	modlen = len - markerlen;
	if (modlen <= sizeof(ms)) {
		printf("ret=%d san=%d sig_len=0 signed_len=0\n", -EBADMSG, -EBADMSG);
		return 0;
	}
	memcpy(&ms, buf + modlen - sizeof(ms), sizeof(ms));
	ret = mod_check_sig(&ms, modlen, "module");
	clean = ms;
	clean.algo = clean.hash = clean.signer_len = clean.key_id_len = 0;
	clean.__pad[0] = clean.__pad[1] = clean.__pad[2] = 0;
	clean.id_type = PKCS7;
	san = mod_check_sig(&clean, modlen, "clean");
	printf("ret=%d san=%d sig_len=%u signed_len=%zu\n", ret, san, ntohl(ms.sig_len),
	       san == 0 ? modlen - sizeof(ms) - ntohl(ms.sig_len) : (size_t)0);
	return 0;
}
""")
    run(["gcc", "-w", "-I", k, "-o", k + "/kcheck", k + "/driver.c", k + "/module_signature.c"])

def kernel_says(path):
    """Both tags of mod_check_sig must agree; returns the line."""
    outs = [run([WORK + "/kc-" + t + "/kcheck", path]).stdout.decode().strip() for t in TAGS]
    if outs[0] != outs[1]:
        raise SystemExit("v6.12 and v7.3 disagree on %s: %s" % (path, outs))
    return outs[0]

# ---- 2. keys -----------------------------------------------------------------------------------------------------
KEYS = {}
for name, newkey in (("rsa", ["rsa:2048"]), ("ec", ["ec", "-pkeyopt", "ec_paramgen_curve:P-256"])):
    k = f"{WORK}/{name}.key.pem"
    c = f"{WORK}/{name}.cert.pem"
    run(["openssl", "req", "-new", "-x509", "-newkey", *newkey, "-nodes", "-keyout", k, "-out", c, "-days", "30",
         "-subj", "/CN=kmodkit throwaway signer", "-sha256"])
    KEYS[name] = (k, c)

# ---- 3. the sample -----------------------------------------------------------------------------------------------
mods = []
for dp, _, fs in os.walk(KDIR):
    for fn in fs:
        if fn.endswith(".ko"):
            p = os.path.join(dp, fn)
            mods.append((os.path.getsize(p), os.path.relpath(p, KDIR).replace(os.sep, "/")))
mods.sort()
idx = sorted({round(i * (len(mods) - 1) / (COUNT - 1)) for i in range(COUNT)})
sample = [mods[i] for i in idx]
log("sample of %d of %d modules, %d to %d bytes" % (len(sample), len(mods), sample[0][0], sample[-1][0]))

VARIANTS = [  # (sign-file tag, key, digest)
    ("v6.12", "rsa", "sha256"), ("v6.12", "rsa", "sha512"), ("v7.3", "rsa", "sha256"),
    ("v6.12", "ec", "sha384"), ("v7.3", "ec", "sha512"),
]

def vname(v):
    return "%s-%s-%s" % v

def flat(rel):
    return rel.replace("/", "__")

def kmod_view(path):
    d = {}
    for f in ("sig_id", "signer", "sig_key", "sig_hashalgo", "signature"):
        p = run(["modinfo", "-F", f, path], check=False)
        d[f] = p.stdout.decode("utf-8", "replace").strip()
    d["signature"] = re.sub(r"[^0-9A-Fa-f]", "", d["signature"]).lower()
    return d

def asn1(p7s):
    t = run(["openssl", "asn1parse", "-inform", "DER", "-in", p7s]).stdout.decode()
    lines = t.splitlines()
    signed_data = any("pkcs7-signedData" in l for l in lines)
    certs = any(re.search(r"d=3 .*cont \[ 0 \]", l) for l in lines)
    attrs = any(("messageDigest" in l or "signingTime" in l) for l in lines)
    oids = re.findall(r"d=5 .*OBJECT\s+:(\w+)", t)
    serial = re.findall(r"d=6 .*INTEGER\s+:([0-9A-F]+)", t)
    return signed_data, certs, attrs, oids[0] if oids else "", serial[0] if serial else ""

def sign(variant, src, dest):
    tag, key, h = variant
    k, c = KEYS[key]
    run([WORK + "/sf-" + tag + "/sign-file", "-p", h, k, c, src, dest])

def cms_verify(p7s, content, key):
    p = run(["openssl", "cms", "-verify", "-binary", "-inform", "DER", "-in", p7s, "-content", content,
             "-certfile", KEYS[key][1], "-noverify", "-out", "/dev/null"], check=False)
    return p.returncode

lines = []
for v in VARIANTS:
    lines.append("V\t%s\t%s\t%s\t%s" % (vname(v), *v))
    os.makedirs(f"{OUT}/signed/{vname(v)}", exist_ok=True)
    os.makedirs(f"{OUT}/p7s/{vname(v)}", exist_ok=True)
os.makedirs(f"{OUT}/corrupt", exist_ok=True)

n_signed = 0
identical = {}  # (module, key, digest) -> {tag: signed bytes}
for size, rel in sample:
    orig = open(f"{KDIR}/{rel}", "rb").read()
    assert len(orig) == size
    work_mod = f"{WORK}/m.ko"
    shutil.copy(f"{KDIR}/{rel}", work_mod)
    short = f"{WORK}/short.bin"
    long_ = f"{WORK}/long.bin"
    open(short, "wb").write(orig[:-1])
    open(long_, "wb").write(orig + b"\0")
    for v in VARIANTS:
        dest = f"{OUT}/signed/{vname(v)}/{flat(rel)}"
        sign(v, work_mod, dest)
        shutil.move(work_mod + ".p7s", f"{OUT}/p7s/{vname(v)}/{flat(rel)}")
        p7s = f"{OUT}/p7s/{vname(v)}/{flat(rel)}"
        signed = open(dest, "rb").read()
        sig = open(p7s, "rb").read()
        # what sign-file's source says the file is: module, signature, 12-byte block, marker
        assert signed[:size] == orig
        assert signed[size:size + len(sig)] == sig
        assert signed[size + len(sig):size + len(sig) + 12] == bytes([0, 0, 2, 0, 0, 0, 0, 0]) + len(sig).to_bytes(4, "big")
        assert signed[size + len(sig) + 12:] == MARK
        identical.setdefault((rel, v[1], v[2]), {})[v[0]] = signed
        ok = cms_verify(p7s, work_mod, v[1])
        neg_short = cms_verify(p7s, short, v[1])
        neg_long = cms_verify(p7s, long_, v[1])
        sd, certs, attrs, oid, serial = asn1(p7s)
        km = kmod_view(dest)
        ks = kernel_says(dest)
        lines.append("S\t" + "\t".join([
            vname(v), rel, str(size), str(len(sig)), str(len(signed)),
            str(ok), str(neg_short), str(neg_long), str(int(sd)), str(int(certs)), str(int(attrs)), oid, serial,
            q(ks), q(km["sig_id"]), q(km["signer"]), q(km["sig_key"]), q(km["sig_hashalgo"]), km["signature"]]))
        n_signed += 1
    log("signed", rel)

same = {}
for (rel, key, h), by in identical.items():
    if len(by) == 2:
        same[(key, h)] = same.get((key, h), 0) + (1 if by["v6.12"] == by["v7.3"] else 0)
        same[(key, h, "of")] = same.get((key, h, "of"), 0) + 1

# ---- 4. corrupted variants ---------------------------------------------------------------------------------------
base_variant = ("v6.12", "rsa", "sha256")
picks = [sample[0], sample[len(sample) // 2], sample[-1]]

def be(n):
    return n.to_bytes(4, "big")

def patch_info(b, off, val):
    """info block starts at len-40; off is the byte index within it"""
    i = len(b) - 40 + off
    r = bytearray(b)
    if isinstance(val, bytes):
        r[i:i + len(val)] = val
    else:
        r[i] = val
    return bytes(r)

def cases(b):
    n = len(b)
    at = n - 40           # first byte of the information block
    sl = int.from_bytes(b[at + 8:at + 12], "big")
    c = {}
    c["marker_first_flip"] = b[:n - 28] + bytes([b[n - 28] ^ 1]) + b[n - 27:]
    c["marker_mid_flip"] = b[:n - 14] + bytes([b[n - 14] ^ 1]) + b[n - 13:]
    c["marker_nl_to_cr"] = b[:-1] + b"\r"
    c["marker_drop_last"] = b[:-1]
    c["marker_extra_byte"] = b + b"\0"
    c["siglen_plus1"] = patch_info(b, 8, be(sl + 1))
    c["siglen_minus1"] = patch_info(b, 8, be(sl - 1))
    c["siglen_zero"] = patch_info(b, 8, be(0))
    c["siglen_eq_room"] = patch_info(b, 8, be(at))
    c["siglen_room_minus1"] = patch_info(b, 8, be(at - 1))
    c["siglen_room_plus1"] = patch_info(b, 8, be(at + 1))
    c["siglen_max"] = patch_info(b, 8, be(0xFFFFFFFF))
    c["siglen_2p31"] = patch_info(b, 8, be(0x80000000))
    c["siglen_little_endian"] = patch_info(b, 8, sl.to_bytes(4, "little"))
    c["algo_1"] = patch_info(b, 0, 1)
    c["hash_1"] = patch_info(b, 1, 1)
    c["hash_9"] = patch_info(b, 1, 9)
    c["signer_len_1"] = patch_info(b, 3, 1)
    c["key_id_len_1"] = patch_info(b, 4, 1)
    c["pad0_1"] = patch_info(b, 5, 1)
    c["pad1_1"] = patch_info(b, 6, 1)
    c["pad2_1"] = patch_info(b, 7, 1)
    c["pad_ff"] = patch_info(b, 5, b"\xff\xff\xff")
    for t in (0, 1, 3, 255):
        c["id_type_%d" % t] = patch_info(b, 2, t)
    c["id_type_0_algo_1"] = patch_info(patch_info(b, 2, 0), 0, 1)
    c["id_type_7_all_nonzero"] = patch_info(patch_info(patch_info(b, 2, 7), 0, 1), 3, 1)
    c["tail_marker_only"] = b[-28:]
    c["tail_marker_plus_5"] = b[-33:]
    c["tail_block_only"] = b[-40:]
    c["tail_block_plus_1"] = b[-41:]
    c["tail_100"] = b[-100:]
    # a minimal "module" of one byte and a zero-length signature: the smallest file the kernel accepts
    c["one_byte_zero_sig"] = b"\x7f" + bytes([0, 0, 2, 0, 0, 0, 0, 0]) + be(0) + MARK
    c["zero_bytes_zero_sig"] = bytes([0, 0, 2, 0, 0, 0, 0, 0]) + be(0) + MARK
    return c

cases_done = 0
for size, rel in picks:
    signed = open(f"{OUT}/signed/{vname(base_variant)}/{flat(rel)}", "rb").read()
    cs = cases(signed)
    # signed twice: sign-file over a module that already carries a signature
    twice = f"{WORK}/twice.ko"
    shutil.copy(f"{OUT}/signed/{vname(base_variant)}/{flat(rel)}", twice)
    dest2 = f"{WORK}/twice-out.ko"
    sign(base_variant, twice, dest2)
    cs["signed_twice"] = open(dest2, "rb").read()
    for name, data in cs.items():
        fn = f"{OUT}/corrupt/{name}__{flat(rel)}"
        open(fn, "wb").write(data)
        km = kmod_view(fn)
        lines.append("C\t" + "\t".join([name, rel, str(len(data)), q(kernel_says(fn)), q(km["sig_id"]), q(km["signer"]),
                                         q(km["sig_key"]), q(km["sig_hashalgo"]), km["signature"]]))
        cases_done += 1
    log("corrupted", rel)

open(f"{OUT}/truth.tsv", "w", newline="\n").write("\n".join(lines) + "\n")
def ver(args):
    return run(args).stdout.decode().strip().splitlines()[0]
meta = {
    "modules_in_kernel": len(mods),
    "sample": len(sample),
    "smallest": sample[0], "largest": sample[-1],
    "signed_files": n_signed,
    "corrupt_files": cases_done,
    "variants": [vname(v) for v in VARIANTS],
    "v6.12_vs_v7.3_identical_output": {"%s-%s" % k[:2] if len(k) == 2 else "%s-%s-of" % k[:2]: n for k, n in same.items()},
    "openssl": ver(["openssl", "version"]),
    "gcc": ver(["gcc", "--version"]),
    "kmod": ver(["modinfo", "--version"]),
}
open(f"{OUT}/_meta.json", "w").write(json.dumps(meta, indent=1) + "\n")
print(json.dumps(meta))
'''


def wsl(distro: str, *args: str) -> bytes:
    return subprocess.run(["wsl", "-d", distro, "-e", *args], capture_output=True, check=True).stdout


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--out", required=True, help="output directory; must be outside the repository")
    ap.add_argument("--src", required=True, help="directory with the hand-fetched kernel sources (see the docstring)")
    ap.add_argument("--distro", default="archlinux")
    ap.add_argument("--kernel", help="release under /lib/modules (default: uname -r of the distro)")
    ap.add_argument("--count", type=int, default=20, help="modules to sign, evenly spaced by size")
    a = ap.parse_args()
    out = Path(a.out).resolve()
    repo = Path(__file__).resolve().parent.parent
    if repo in out.parents or out == repo:
        print("refusing to write inside the repository", file=sys.stderr)
        return 2
    out.mkdir(parents=True, exist_ok=True)
    kernel = a.kernel or wsl(a.distro, "uname", "-r").decode().strip()
    cfg = {
        "src": wsl(a.distro, "wslpath", "-u", Path(a.src).resolve().as_posix()).decode().strip(),
        "out": wsl(a.distro, "wslpath", "-u", out.as_posix()).decode().strip(),
        "kernel_dir": f"/lib/modules/{kernel}/kernel",
        "count": max(2, a.count),
    }
    p = subprocess.run(["wsl", "-d", a.distro, "-e", "python3", "-c", HELPER, json.dumps(cfg)], text=True)
    return p.returncode


if __name__ == "__main__":
    raise SystemExit(main())
