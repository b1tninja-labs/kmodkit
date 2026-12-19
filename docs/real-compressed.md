# Real modules, compressed: `.ko.gz`, `.ko.xz`, `.ko.zst` (row `real.compressed`, input R4)

What was measured, with what, and what it does and does not prove.

## Input

- The 924 real unsigned in-tree x86-64 modules of kernel `6.6.87.2-microsoft-standard-WSL2` (the Arch Linux WSL2
  distribution; the set `real.modinfo` used, `docs/real-modinfo.md`). 189 413 208 bytes in all; smallest `lib/crc8.ko`
  (5 440 bytes), largest `drivers/gpu/drm/amd/amdgpu/amdgpu.ko` (**18 311 256 bytes**).
- No distribution ships compressed modules here, so **we made them**, inside the distribution, with its own tools:
  gzip 1.15, xz (XZ Utils) 5.8.5, zstd CLI v1.6.0. Ground truth is kmod 34.4 (`modinfo -0`, `depmod`) on every file.
  kmodkit is not used to make any of it.
- Compression commands are the kernel's: `scripts/Makefile.modinst` at v6.12 and v7.3 (identical) has
  `gzip -n -f`, `xz --check=crc32 --lzma2=dict=1MiB -f` and `zstd --rm -f -q` (`gzip-kernel`, `xz-kernel`, `zstd-kernel`).
  Nothing was written from memory: the Makefile and kmod's `libkmod-file{,-xz,-zstd,-zlib}.c` at v34.4 were read
  (`docs/sources.md`).

## How to repeat

    python tools/real_compressed_truth.py --out <dir outside the repository> [--sample 64] [--full]
    KMODKIT_REAL_KERNEL_DIR=<modules dir> KMODKIT_REAL_TRUTH=<dir> \
    KMODKIT_REAL_DECOMPRESS="python -I <abs path>/tools/real_compressed_decompress.py" \
        cargo test --release --test real_compressed -- --ignored --nocapture

The script refuses an `--out` inside the repository, never writes under `/lib/modules` and never uses sudo (work files
are in the distribution's `/tmp`). With `--sample 64 --full` it wrote 4727 variants (574 MB, outside the repository); the test took 21 minutes (a Python process per decompression). `KMODKIT_REAL_DECOMPRESS` is a program
and its arguments split on white space (give it a path the program itself can open: on Windows a `/d/...` path from Git
Bash does not work, `D:/...` does); the test appends `gzip|xz|zstd` and the cap. The crate stays dependency-free: the
test supplies the `Decompressor`, a child process running `tools/real_compressed_decompress.py` (Python 3.14 `zlib`,
`lzma`, `compression.zstd`, a cap enforced as the output grows).
`tests/compress_shapes.rs` pins the seam facts below with synthetic bytes and runs in the normal suite.

## What kmod 34.4 does (read from its source; the file-size limit is source only, the rest was also observed)

- `libkmod-file.c` picks the format from the first six bytes only (never the file name): zstd `28 B5 2F FD`, xz
  `FD 37 7A 58 5A 00`, gzip `1F 8B`; anything else is read as an uncompressed ELF. A file shorter than six bytes is refused.
- xz: `lzma_stream_decoder(.., LZMA_CONCATENATED)`, so several concatenated streams are read and cut-off or trailing garbage
  is an error. gzip: `gzread` until it returns 0 (several members; trailing bytes that are not a member are not an error).
  zstd: `ZSTD_getFrameContentSize` of the **first** frame must be known and non-zero, and one `ZSTD_decompress` goes into a
  buffer of that size.

## Result

4727 variants of 924 modules (a 64-module sample of every size rank, tiny to the largest six, got every setting; the
other 860 got the three kernel settings). The test passed with these counts:

| checked | count |
|---|---|
| `Compression::sniff` equals the leading-byte format the tool computed itself | 4727 of 4727 |
| `Compression::from_suffix` equals the format the file name says | 4727 of 4727 |
| compressed files kmod loads (`modinfo -0` equals the original's, bar the file name) whose `plain_module` output is **byte-identical** to the original, with the cap set to exactly the module size | 4134 of 4134 (924 distinct modules) |
| of those, `Module::parse` of the output equals `Module::parse` of the original (ELF, `.modinfo`, imports, exports, own name, signature, warnings) | 4134 of 4134 |
| of those (kernel settings), a cap of size-1 gives `Error::TooLarge`, not a short module | 2772 of 2772 |
| plain ELF bytes under a `.gz`, `.xz` or `.zst` name, and each format under another format's suffix (`*-as-*`), read from the bytes: borrowed (no decompression) or decompressed as the bytes say | 13 modules x 6 = 78 |
| variants kmod refuses where this pipeline also refuses (error from the decompressor, or from `Module::parse` for the shapes no magic claims): `lzma-alone`, leading skippable frame, truncated by half, one flipped byte, empty, magic only, xz and zstd trailing garbage, xz cut by one byte | all of them, except the 218 listed under Differences |
| cut at random places, one bit flipped, 0-6 bytes only, 17 bytes of garbage appended: `plain_module` then `Module::parse`, three smallest modules per format | 504 mutants, no panic (41 were still accepted by the decompressor and then parsed or refused without a panic) |
| depmod: `depmod -b` over a scratch tree of the 64 sampled modules as `.ko`, `.ko.gz`, `.ko.xz`, `.ko.zst`: `modules.dep`, `.alias`, `.symbols`, `.softdep`, `.devname` equal after the suffix is stripped | equal in all three formats (64 `modules.dep` lines, 1517 `modules.alias` lines) |

Settings that kmod loads and `plain_module` read back identically (64 modules each unless noted): `gzip -1`, `-9`, default
(file name and mtime in the header), two gzip members, a gzip member followed by four zero bytes; xz default (CRC64), `-0`,
`-9e` (57), `--check=sha256`, `--check=none`, `--block-size=4096` (several blocks: up to 4471 blocks in one file), `-T2
--block-size=65536`, two xz streams, the x86 BCJ filter; zstd `-1`, `-19` (57), `--ultra -22` (57), `--no-check`, `-T0`,
`--long=27`, a trailing skippable frame. The three kernel settings: 924 each.

### Differences

None is a bug of the crate; each is a decision of the test's decompressor or a fact about kmod.

- **kmod refuses, the decompressor reads** (192 variants): zstd made from a pipe (`zstd -c < file`; the frame does not
  state its content size: kmod's "Failed to determine decompression size"), zstd made of two frames (kmod sizes its buffer by
  the first frame, so even frames that do state their size fail; this is also why a multi-frame `.ko.zst` is not an
  interchange shape), and the same two frames from a pipe. A streaming decompressor reads all three. A caller that
  wants to match what the loader tools accept should refuse these; `kmodkit` has no say, the decompressor is the caller's.
- **kmod loads, the decompressor refuses** (26 variants): a gzip file with its last byte cut (the trailer's length field
  short; zlib's `gzread` does not complain) and a gzip member followed by `JUNKJUNK` (zlib ignores trailing bytes that are not a
  member). The Python reader is strict on both. Corrupt files, so not a concern for the crate.
- `xz --format=lzma` (lzma-alone) and a zstd file that begins with a skippable frame are in no format kmod's magic list names:
  kmod reads them as an ELF and fails; `sniff` gives `None` and `plain_module` hands the bytes back, and `Module::parse`
  refuses them (64 variants each).
- `kmod` and `plain_module` both ignore the file name; `from_suffix` is only the name's claim (`Compression::from_suffix`
  also says `Gzip` for any name ending `.gz`, which is what a module path needs, not a general file-type test).

### Caps

`src/compress.rs` has no constant cap: `plain_module` takes `max_output` from the caller, passes it to the decompressor and
checks the length it gets back (`Error::TooLarge("decompressed module")` above it); a file that is not compressed is returned
borrowed whatever the cap. The caller's cap has to be at least the largest real module, **18 311 256 bytes**
(`amdgpu.ko`); every one of the 4134 loadable variants read with a cap of exactly its module's size, so a bomb guard at that
size rejects no real module, and a cap one byte short rejects every kernel-setting variant. Observed compression
ratios of the kernel settings: gzip 1.00 to 7.54, xz 1.00 to 12.44, zstd 1.00 to 7.97 (`kernel/kheaders.ko`, which carries a
compressed tarball, is 1.00; the best, `option.ko` with xz, is 12.4), so a ratio-based guard of 64x is a very wide margin,
and a fixed cap of 256 MiB is about 14 times the largest module. The crate recommends neither number: it ships no policy.
The largest compressed file read was 4 828 635 bytes (`amdgpu` at `gzip -1`).

## What this does not prove

- **The files were compressed by us**, with the distribution's gzip, xz and zstd and the kernel's documented options, not
  by a distribution's build: no distribution's package, build host, tool version or option drift (a distribution may use
  other levels, `xz -T`, `zstd -T0 --long`, `--rsyncable`, a different xz dictionary) is covered. The 29 settings
  are the shapes the tools can produce, not the shapes any particular distribution ships.
- **No distribution kernel**: the modules are WSL2's 6.6.87.2 build (Microsoft config), unsigned, with no vermagic or
  config variety of Fedora, Arch, Debian or Ubuntu kernels, and only x86-64.
- **No signed-then-compressed module.** The kernel signs, then compresses (`Makefile.modinst`: `sign` before `gzip`, `xz`,
  `zstd`), so a distribution `.ko.xz` decompresses to a file with a signature trailer (`real.sig`, R3, still unseen). Nothing
  here has a trailer; `Module::parse` of a decompressed signed module is checked synthetically only.
- **The decompressor is the test's, not the crate's.** What `plain_module` proves is the seam: format identification,
  the cap, the borrow, and that a faithful decompressor's output reads as the same module. It says nothing about the
  correctness of any decompressor, and Python 3.14's `zlib`, `lzma` and `compression.zstd` are one choice among several.
- Not covered: kmod's `.ko.zst` read with a `libzstd` other than the 1.x one in the distribution, a dictionary-compressed
  zstd frame, an xz stream with a filter chain other than LZMA2 and the x86 BCJ one, files of other architectures, and any
  module larger than 18 MB.
- kmod 34.4 only. `modinfo` and `depmod` of other versions may accept the shapes listed above as refused (v34.x has
  moved its decompressors to `libkmod-file-*.c`; older kmod linked or loaded them differently).
