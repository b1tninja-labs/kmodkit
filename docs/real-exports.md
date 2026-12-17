# Real modules: exports and the module name

Measured 2026-12-16 on the Arch Linux WSL2 distribution: kernel `6.6.87.2-microsoft-standard-WSL2`, kmod 34.4, GNU
binutils (`readelf`, `objdump`) of that distribution. Input: all 924 `.ko` under `/lib/modules/<release>/kernel`, uncompressed,
unsigned, x86-64, read through `\\wsl.localhost\archlinux\usr\lib\modules\...` (note `/lib` is a link to `usr/lib`; the
`\\wsl$` form also works from PowerShell but not through Git Bash). Nothing was written under `/lib/modules`; no module,
kernel file or tool output is in the repository.

## What was run

- `tools/real_truth_exports.py KERNEL_DIR OUT_DIR` (Python, standard library; run where kmod and binutils live) writes
  `OUT_DIR/truth.tsv` and `summary.txt` outside the repository.
- `tests/real_exports.rs`, `#[ignore]`d, reads every module with `Module::parse`, `Module::this_module_name` and
  `Module::exports` and compares with the truth. Set `KMODKIT_REAL_KERNEL_DIR` and `KMODKIT_REAL_TRUTH`, then
  `cargo test --test real_exports -- --ignored --nocapture`. It also holds the synthetic test of the name accessor, which
  runs without those variables.

## How kmod reads exports (kmod v34.4, `libkmod/libkmod-elf.c`, read, not copied)

`kmod_elf_get_symbols` looks for `__crc_<name>` symbols in `.symtab`; with none (every module here, since v5.19 the CRC is a
literal word in `__kcrctab`, not a symbol) it falls back to `kmod_elf_get_symbols_symtab`, which returns **every non-empty
NUL-terminated string of `__ksymtab_strings` with CRC 0**. So kmod:

- gives names but never a CRC for these modules (`modprobe --show-exports` prints `0x00000000` throughout);
- cannot tell a symbol namespace from a symbol: the namespace strings are in `__ksymtab_strings` and are listed as exports
  (9 modules here: `IIO_ST_SENSORS`, `NET_MANA`, `IWLWIFI`, `USB_STORAGE` and others);
- has no GPL flag at all, and skips the empty namespace (the empty string).

So kmod is the ground truth for the set of strings only. The CRC, GPL flag and namespace come from the independent
binutils view, below; the comparison with kmod is "export names plus namespaces equals kmod's strings".

## The binutils view (third view)

For each of `__ksymtab` and `__ksymtab_gpl`: `readelf -rW` of its `.rela__ksymtab*` section (entries are three 4-byte
place-relative fields, `value`, `name`, `namespace`; each name and namespace relocation targets an offset in
`__ksymtab_strings`, resolved from `readelf -x`), `readelf -x __kcrctab*` for the CRC words (index-paired), and the table
the entry is in for the GPL flag. 285 of the 924 modules were also re-read with `objdump -s -j __kcrctab*` by a second script
(outside the repository): all CRC tables matched. The module name is the NUL-terminated string at byte 24 of
`readelf -x .gnu.linkonce.this_module`, beside `modinfo -F name` (kmod) and the `name=` field of `.modinfo`
(`readelf -p`; present in all 924).

## Results

| | |
|---|---|
| modules | 924 |
| modules with exports | 285 (639 export nothing: no `__ksymtab*` section with bytes) |
| exports | 6451 (3891 `EXPORT_SYMBOL_GPL`, 2560 plain), 153 of them with a namespace in 9 modules |
| layout seen (`Exports::layout`) | `Prel32Ns` 285, `None` 639; no other value on 6.6 |
| errors, `Unsupported`, panics | 0 (each module read inside `catch_unwind`) |
| name, CRC, GPL flag, namespace per export | equal to the binutils view on all 6451 |
| export names plus namespaces against kmod's strings | equal on all 924 (kmod's strings that are not exports are namespaces only) |
| time | 59 ms (release) for `parse`, `this_module_name` and `exports` over 189 MB of modules, file reads excluded |

`this-module.name`: the name at `3 * word` bytes (24 on x86-64) of `.gnu.linkonce.this_module` is the module name in all 924
modules: it equals `modinfo -F name` and the `.modinfo` `name=` field in every one, and equals the file name with `-` and `_`
treated alike (as `modprobe` does) in every one; 164 files have a `-` in the file name that the name spells `_`. The
accessor is `Module::this_module_name`; its synthetic test puts a sentinel at `2 * word` to show the offset.

`kmod strings with no export 0`: no module has strings in `__ksymtab_strings` and an empty export table.

## Differences and bugs

None: the first full run had 0 differences, so no fix to `src/exports.rs` or `src/symtab.rs` was needed. The check was shown
able to fail: with one CRC in a copy of the truth changed the test reports it, naming module and export. The relocation
targets are against *local named symbols* (`__kstrtab_<name>`, `__kstrtabns_<name>`, `st_value` an offset into
`__ksymtab_strings`; the empty namespace is a symbol at a NUL byte), not against the section symbol: that form is what real
6.6 modules use and what the synthetic emitter's section-symbol form does not cover. The reader handled it unchanged.

Not compared: the `value` field of an export (where the object is), which no tool above prints in a form that is not the
symbol name itself.

## Which inputs this satisfies

- R1 (`exports.real`): satisfied in part. A real in-tree `.ko` with exports is read, but there is **no `Module.symvers`**
  (Arch ships none for this WSL2 kernel), so the comparison is with kmod's strings and binutils, not with `Module.symvers`
  lines. The row's Anchor reads "equal the `Module.symvers` lines"; this is an equivalent, not that.
- R2 (`exports.real`, `this-module.name`): 6.6 x86-64 only. The `struct module` offset is confirmed on x86-64
  (word 8). **Not covered**: arm64, any ELF32 module (the 4-byte word is untested on a real file), big-endian.
- Not covered by anything here: the v7.1 `__kflagstab` form (R7), pre-v5.19 `__crc_` symbol CRCs, `_unused` and
  `_gpl_future` tables, compressed or signed modules (R3, R4), a loader-side cross-check by loading the module.
