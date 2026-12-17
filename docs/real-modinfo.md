# Real modules: `.modinfo`, imports and `explain` (rows `real.modinfo`, `real.versions`)

What was measured, with what, and what it does and does not prove.

## Input

- Kernel `6.6.87.2-microsoft-standard-WSL2`, x86-64, the Arch Linux WSL2 distribution: 924 in-tree `.ko` files under
  `/lib/modules/6.6.87.2-microsoft-standard-WSL2/kernel`, uncompressed, unsigned, one `vermagic`
  (`6.6.87.2-microsoft-standard-WSL2 SMP preempt mod_unload modversions `).
- Tools that wrote the ground truth: kmod 34.4 (`modinfo -0`, `modprobe --dump-modversions`, `modprobe --show-exports`)
  and GNU binutils 2.47 `readelf`. kmodkit is not used to make the truth.
- No `Module.symvers` exists for this kernel. The export table (`_exports.tsv`, 6451 rows, `crc symbol module kind
  namespace`) is built from the modules' own `__ksymtab[_gpl]` and `__kcrctab[_gpl]`.

## How to repeat

    python tools/real_truth_modinfo.py --out <dir outside the repository>
    KMODKIT_REAL_KERNEL_DIR=<modules dir> KMODKIT_REAL_TRUTH=<dir> cargo test --release --test real_modinfo -- --ignored --nocapture

From Windows the modules directory is reachable as `\\wsl.localhost\<distro>\usr\lib\modules\<release>\kernel`
(`wsl -e wslpath -w` prints the form; `\\wsl$` did not resolve on the machine used). The script refuses an `--out` inside
the repository. Nothing real is stored in the repository.

## Two things about kmod

- `modprobe --show-exports` prints `0x00000000` for every CRC of these modules (6604 of 6604 lines): kmod 34.4 does not read
  `__kcrctab` here. It is therefore not a CRC source for exports. The script pairs each `__ksymtab` entry (twelve bytes, three
  PC-relative fields) with the same-index word of `__kcrctab`, naming the entry by the relocation that points at
  `__kstrtab_<name>`, all read with `readelf`. kmod's name list is kept only as a cross-check.
- kmod lists a namespace as if it were an exported name (`IIO_ST_SENSORS` among the exports of `st_accel`); 9 modules
  export under a namespace. And `modinfo -0` rewrites `parm`/`parmtype` into `name:description (type)` lines, in reverse
  order, so those two tags are compared as a set of rebuilt lines, everything else tag by tag in file order.

## Result

924 of 924 modules read; **0 differences, 0 kmodkit bugs**.

| compared | count |
|---|---|
| `.modinfo` entries, byte for byte against `readelf -x .modinfo` (`key=value`, order) | 22348 |
| tags and order against `modinfo -0` (all but `parm`/`parmtype`) | 924 modules |
| `parm` sets (rebuilt from `parm` and `parmtype` as kmod prints them) | 1394 lines |
| `vermagic`, `srcversion`, `name`, `license`, `retpoline`, `depends`, `intree` | every module |
| `alias` lists, count and values, order | 11006 |
| import names and CRCs, in table order, against `--dump-modversions` | 59324 |
| extended pair (`__version_ext_*`) absent | 924 (section absent too) |
| `same_magic` of every module against the kernel's `vermagic` | 924 |

`explain` against the table built from all 924 modules' exports:

- 7428 imports are exported by another module: all `Match`, and the CRC equals kmod's own import value. That the
  independently decoded export CRCs agree with kmod's import CRCs in every one of these also checks the export decoding.
- 51896 imports are not in any module (they are `vmlinux` exports). No CRC source exists for them here, so the test records
  them as `NotExported` and says nothing about their CRC. The loader's comparison for them is **not** validated.
- Synthetic-but-real mismatch: for each of the 422 modules that imports from another module, the CRC of its first such
  import was flipped in the table (`crc ^ 1`). `explain` named exactly the one symbol that the comparison of kmod's import value
  with the altered table disagrees on, with
  `module_crc` equal to kmod's value and `export.crc` the altered one. A deliberately wrong truth file makes the test fail
  (checked once by hand: a changed `retpoline`, a changed import CRC and a changed table row each produced differences).
- "kmod's own check" is a comparison written in the test from kmod's `--dump-modversions` values and the table: kmod 34.4
  has no loader. The loader's wording is not tested here (R6).

## Which inputs this satisfies

- R1: **partly.** A real uncompressed in-tree distribution `.ko` set with `modinfo(8)` output (kmod's) for all of them, but
  there is no distribution `Module.symvers`; the table is rebuilt from module exports, so the modules-to-modules imports
  have an independent CRC source and the `vmlinux` ones do not.
- R6: **not satisfied.** No pair of builds and no `dmesg` text "disagrees about version of symbol". The mismatch is
  synthetic.
- Not covered: signed modules (R3), compressed modules (R4), `depmod` files (R5), any kernel other than 6.6 (so the
  extended version pair is only checked absent, never present), any architecture other than x86-64, 32-bit or big-endian
  layouts, and `exports.real` (export CRCs and namespaces were decoded to build the table, not compared with
  `Module::exports`).
