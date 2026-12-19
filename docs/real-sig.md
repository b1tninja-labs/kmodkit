# Real signed modules: the signature trailer (row `real.sig`, input R3)

What was measured, with what, and what it does and does not prove.

## Input

No distribution-signed module was available (the WSL kernel's modules are unsigned) and nothing was downloaded, so the
signed modules were made here, with the kernel's own signer, from real modules:

- 20 real modules of the Arch WSL2 kernel `6.6.87.2-microsoft-standard-WSL2` (x86-64), out of the 924 of
  `docs/real-modinfo.md`, evenly spaced by size from `lib/crc8.ko` (5 440 bytes) to `amdgpu.ko` (18 311 256 bytes).
- Signer: `scripts/sign-file.c` of Linux **v6.12** and **v7.3** (with `scripts/ssl-common.h`, and the UAPI
  `module_signature.h` for v7.3), fetched by hand from `raw.githubusercontent.com/torvalds/linux/<tag>/` into a scratch
  directory, read for how it builds the CMS (`CMS_NOCERTS | CMS_BINARY | CMS_DETACHED | CMS_NOATTR | CMS_NOSMIMECAP`, no
  signed attributes, no certificates) and the trailer (module bytes, DER CMS, `struct module_signature` with `id_type` 2 and
  `sig_len` big-endian, the 28-byte marker), then **compiled unmodified** with gcc 16.2.1 against OpenSSL 4.1.1 in `/tmp`
  of WSL. Nothing of it is in this repository.
- A throwaway RSA-2048 key and a throwaway P-256 key, each with a self-signed certificate (`CN=kmodkit throwaway signer`),
  made with `openssl req` in `/tmp`.
- 5 signer variants per module: v6.12 RSA sha256, v6.12 RSA sha512, v7.3 RSA sha256, v6.12 EC sha384, v7.3 EC sha512:
  **100 signed modules** (about 103 MB).
- Ground truth, none of it from kmodkit: the detached CMS that `sign-file -p` saved (`.p7s`); `openssl cms -verify -binary
  -inform DER -certfile <cert> -noverify` of that CMS over the unsigned module; `openssl asn1parse` of it; kmod 34.4
  (`modinfo -F sig_id | signer | sig_key | sig_hashalgo | signature`, the reader of `libkmod/libkmod-signature.c` v34.4); and
  the kernel's `mod_check_sig` (`kernel/module_signature.c` v6.12 and v7.3, compiled unmodified with stub headers) called by a
  small driver that follows `module_sig_check` / `mod_verify_sig` (`kernel/module/signing.c`): the marker is looked for only in
  a file longer than the marker, the length passed is the file without the marker. The driver also calls `mod_check_sig` on a
  copy of the block with every field but `sig_len` made valid, which tells a length rejection from a parameter rejection.

## How to repeat

Fetch the sources (the hand-fetched file names the script reads are listed in its docstring), then:

    python tools/real_sig_truth.py --out <dir outside the repository> --src <dir with the fetched sources>
    KMODKIT_REAL_KERNEL_DIR=<modules dir> KMODKIT_REAL_TRUTH=<that dir> cargo test --release --test real_sig -- --ignored --nocapture

The script refuses an `--out` inside the repository and signs only copies of the modules; it only reads `/lib/modules`.
Nothing real is stored in the repository (the output directory was 626 MB).

## Result

100 of 100 signed modules read, **0 differences**; all four sub-checks passed on all of them:

| compared | count |
|---|---|
| `sig::find` finds the trailer; `signed_len` equals the unsigned module's length, and `file[..signed_len]` is the unsigned module byte for byte | 100 |
| the signature data equals the `.p7s` sign-file wrote (so `sig_len`), is one DER `SEQUENCE` that spans exactly the data, `id_type` 2, algo, hash, signer_len, key_id_len and pad all 0, no `Violation` | 100 |
| OpenSSL verified that CMS over exactly the unsigned module (rc 0), and refused it over one byte less and one byte more (rc 4, 4) | 100 each |
| the CMS has no certificates and no signed attributes, and names the asked digest (`asn1parse`) | 100 |
| the kernel's `mod_check_sig` accepted the block, with `sig_len` and the signed length the trailer reader gives | 100 |
| kmod reported `PKCS#7`, signer `kmodkit throwaway signer`, the digest name, the serial as `sig_key`, and its `signature` bytes lie inside the data kmodkit found | 100 |
| `Module::parse` of the signed file equals that of the unsigned one: section headers, class, byte order, machine, `.modinfo` entries, imports, warnings; `image` is the unsigned module; the unsigned original has no trailer | 20 modules x 5 |
| v6.12 and v7.3 `sign-file` produced the same bytes (RSA, sha256; PKCS#1 v1.5 is deterministic) | 20 of 20 |

Because the CMS carries no signed attributes there is no digest inside it to compare. What ties `signed_len` to what
`sign-file` hashed is that OpenSSL verifies the saved CMS over `file[..signed_len]` (equal to the unsigned module) and fails
over one byte more or less.

Corrupted variants: 37 cases on each of three signed modules (smallest, middle, largest; 111 files), each with the
kernel's answer and kmod's:

| kernel (`mod_check_sig` through the driver) | files | kmodkit |
|---|---|---|
| unsigned (marker flipped in its first, middle or last byte, last byte dropped, a byte appended, a file only the marker long) | 18 | `Ok(None)` |
| accepted (`sig_len` +1, -1, 0, room-1, a one-byte module with an empty signature, a module signed twice) | 18 | trailer with the kernel's `signed_len`, no violation |
| `ENOPKG`: `id_type` 0, 1, 3, 255 (also with other fields wrong) | 18 | `Violation::NotPkcs7(id_type)` first, same `signed_len` |
| `EBADMSG` by parameters: `algo`, `hash`, `signer_len`, `key_id_len`, any pad byte non-zero | 27 | `[NonZeroParams]`, same `signed_len` |
| `EBADMSG` by length: `sig_len` equal to or above the room, 2^31, `u32::MAX`, little-endian, short tails and a block with nothing before it | 30 | `Err` |

Also: 106 124 mutated or truncated inputs (every value of each of the 40 trailer bytes, every prefix of two signed modules)
through `sig::find`, and through `Module::parse` for the small one: no panic. Mutation of `src/sig.rs` (signed length off
by one, `>=` turned into `>`, the PKCS#7 type test disabled, the pad bytes not read) each made the test fail.

## What it found

One bug, fixed: a file that is only the 28-byte marker made `sig::find` return `Truncated`, and `Module::parse` the same.
The loader looks for the marker only when `info->len > markerlen` (`module_sig_check`), so such a file is "unsigned module"
(the driver says `unsigned`; kmod also reports no signature). `find` now returns `Ok(None)` for a file no longer than the
marker; files of 29 to 40 bytes still give `Err` (the loader: `modlen <= sizeof(ms)`, `EBADMSG`). Regression test:
`tests/real_sig_regress.rs` (the existing `sig_hostile` assertion for the marker alone, which had encoded the old answer, is
changed with it).

Differences that are not bugs, kept so nobody has to rediscover them:

- kmodkit reports every violation; `mod_check_sig` stops at the first (length, then `ENOPKG`, then `EBADMSG`).
- kmod is more lenient than the kernel where it does not look: it ignores `algo` (below 2), `hash` (below 9), the pad and, for PKCS#7,
  `signer_len` and `key_id_len`, so it prints a signature for blocks the kernel refuses; for `id_type` 0 and 1 it prints
  `PGP` and `X509` (kmodkit never reads those layouts, it reports `NotPkcs7`); for `id_type` 3 and above, `hash` 9 and above
  and `sig_len` 0 it prints nothing although the trailer is there and, for `sig_len` 0, the kernel's check passes.
- kmod's length test is `size < sig_len` (the kernel's is `>=`), so a signature as long as the whole room passes kmod's test;
  OpenSSL then fails to parse it, so kmod printed nothing here either.
- `sig_len` one too long or short passes `mod_check_sig` (the CMS, not the trailer, is what breaks); kmod prints nothing.

## What this does not prove

- The key and certificate are throwaway and self-signed, and the signer is a build of `sign-file.c` on this machine, not a
  distribution's signing flow. Fedora, Ubuntu or Debian add things this run cannot show: a certificate chain or an
  intermediate in the CMS, signed attributes, a different `sign-file` version or hash, an HSM or a PKCS#11 key, a
  `.ko.xz`/`.zst` wrapper (the signature is made before compression; `real.compressed`, R4, is a separate input), and
  other architectures. R3 is satisfied for the trailer layout only as far as `sign-file` writes it; it stays an input
  worth asking for from a real distribution.
- No signature was verified by kmodkit, and none can be: verification is `sbkit`'s. OpenSSL verified the CMS only with
  `-noverify` (no certificate chain, no trust anchor), and the kernel's keyring and `verify_pkcs7_signature` were not
  involved. "The signed length is what `sign-file` hashed" means: the saved CMS verifies over `file[..signed_len]`, and
  not over a byte more or less.
- One kernel's modules (x86-64, ELF64, little-endian, `ET_REL`, 5 KB to 18 MB); the trailer reader never looks at the ELF,
  and 32-bit, big-endian and arm64 modules were not signed.
- The "kernel" ground truth is `mod_check_sig` itself plus a driver of this script's, written from `signing.c` (the marker
  and block-length tests); the loader as a whole was not run, and `CONFIG_MODULE_SIG_FORCE`, lockdown and the
  `MODULE_INIT_IGNORE_*` flags (which make the loader skip the marker) are not modelled.
- Two `sign-file` versions (v6.12, v7.3) and one OpenSSL (4.1.1); older OpenSSL builds (`USE_PKCS7` in v6.12) take a
  different code path in `sign-file` that was not run.
