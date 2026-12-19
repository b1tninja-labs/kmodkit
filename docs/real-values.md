# Real modules: export values and the command line

Measured 2026-12-19 on the same input as `docs/real-exports.md`: Arch Linux WSL2, kernel `6.6.87.2-microsoft-standard-WSL2`, 924
unsigned x86-64 `.ko` under `/lib/modules/<release>/kernel`, kmod 34.4, GNU binutils 2.47. Nothing was written under
`/lib/modules`, and no module, kernel file or tool output is in the repository.

## 1. The `value` of each export

`tools/real_truth_values.py KERNEL_DIR OUT_DIR` (Python, standard library, run where binutils lives) writes
`OUT_DIR/values.tsv` from `readelf` only: `-SW` (section index to name), `-sW` (symbol number to `Ndx`, `st_value`, name) and
`-rW` of `.rela__ksymtab` and `.rela__ksymtab_gpl`. In each 12-byte entry the relocation at `12 * i` is the `value` field;
its symbol number is the high half of `r_info` and its target is `st_value + addend` in the section `Ndx` names (`ABS` is an
absolute value, `UND` an undefined symbol, symbol 0 the addend alone). The export's name is the string the neighbouring
`name` relocation points at in `__ksymtab_strings` (`readelf -x`). `tests/real_values.rs` (`#[ignore]`d; set
`KMODKIT_REAL_KERNEL_DIR` and `KMODKIT_REAL_TRUTH`, then `cargo test --release --test real_values -- --ignored --nocapture`)
maps `Value::Section { index, offset }` to the section's name through the ELF and compares the whole sequence, in table
order, with name, kind, section name and offset.

| | |
|---|---|
| modules with exports | 285 of 924 |
| exports compared | 6451 |
| `Value::Section` | 6451 (`.text` 6063, `.data` 115, `.static_call.text` 77, `__tracepoints` 75, `.rodata` 55, `.bss` 44, `.data..read_mostly` 20, `.noinstr.text` 2) |
| `Value::Absolute`, `Value::Undefined` | 0 each: **no real module here has one**; only the synthetic tests cover those arms |
| differences | 0 |

Every `value` relocation here is against a global named symbol (a function or object), never a section symbol, so the
section index comes from the symbol's `Ndx`. The check can fail: with one offset and one section name changed in a copy of
the truth the test reported the module, export, and both values (checked once by hand).

The `S + A` target is the operation's meaning for the place-relative form too (`S + A - P`, the loader adds `P` back); binutils
does not apply it for us, so this is the same formula on both sides. What is independent is the symbol choice, the section
names and offsets, and the `Ndx` of each symbol.

## 2. The command line over all 924 modules

`tools/real_cli_check.py --kmodkit BIN --kernel KERNEL_DIR --out OUT_DIR` (standard library; run where kmod and binutils
live, with a `kmodkit` built for that machine; refuses an `--out` inside the repository). Here it ran in WSL against a
release build made with `CARGO_TARGET_DIR` outside the tree. It builds `OUT_DIR/Module.symvers` itself from `readelf`
(`__ksymtab*` relocations, `__kcrctab*` words; lines `0x<crc>`, symbol, module, `EXPORT_SYMBOL[_GPL]`, namespace, tab
separated, the form current modpost writes; 6451 lines, no name exported twice) and checks:

| check | result |
|---|---|
| `kmodkit info`: exit 0, empty stderr, no `warning:` line, 924 modules | all |
| `name`, `license`, `vermagic`, `srcversion`, alias count, `import_ns` lines equal `modinfo -F` | all |
| `depends` equals `modinfo -F depends` | all (see below) |
| `versions:` equals the `modprobe --dump-modversions` line count | 59324 imports |
| `exports:` and every `export:` line (name, CRC, GPL, namespace) equal `readelf` | 6451 exports |
| export names plus namespaces equal kmod's `--show-exports` strings | all |
| `kmodkit explain` against the table: no stderr, `not exported by this kernel:` lines exactly the imports absent from the table, `disagrees` lines exactly the imports whose table CRC differs, exit 1 iff any | 7428 imports found in the table (all match), 51896 not in it (`vmlinux`); 0 disagreements |
| a flipped CRC (`^ 1` of the first imported-from-a-module symbol in the table) | 422 modules: each exit 1, exactly that symbol, module CRC and flipped CRC named, empty stderr |
| missing module file, missing `Module.symvers`, no arguments | exit 2, a one-line message on stderr, usage with no arguments; no panic |
| time | `info` over 924 modules 1.07 s serial (slowest 13 ms, process start included); `explain` 9.4 s serial (about 10 ms each: reading and indexing the 6451-line table, per process) |

Differences: none that are bugs, so no source file changed and no regression test was added. One presentation fact the first
run showed, from the script's own expectation and not the crate: `depends=` present but empty prints `depends: ` (an empty
list); `-` is printed only when the tag is absent. `modinfo -F depends` prints nothing in both cases. The script accepts
both for an empty kmod value.

The check can fail: a wrapper that changed `exports: 3` to `exports: 4` made it report 457 problems, naming the modules.

## Which open parts of `exports.real` this closes

Only the **`value`** part. Still open, unchanged: arm64 (and ELF32, big-endian), a real `Module.symvers` (the table above is
built from the modules themselves, and `vmlinux` exports are absent, so the CRC comparison of imports from the kernel proper
is still not validated), and the v7.1 `__kflagstab` layout. Also not covered: a real module with an `Absolute` or `Undefined`
value, pre-v5.19 `__crc_` symbol CRCs, signed or compressed modules.
