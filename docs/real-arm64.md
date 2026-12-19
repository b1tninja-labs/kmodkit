# arm64 and v7.x exports from a real toolchain

Measured 2026-12-19. No arm64 or v7.1 kernel module was available, so this builds objects with a real toolchain from the
kernel's own export macros and linker scripts, and reads them with `Module::exports`. It is a toolchain run, not a distribution
run: see "What this does not prove".

## Tools

Arch Linux WSL2 (x86-64 host): `clang` 23.1.5 and `ld.lld` (LLD 23.1.5) with the `aarch64`, `aarch64_be` and `x86-64` targets;
`llvm-readelf` 23.1.5 (the ground truth, `--elf-output-style=JSON` for sections, symbols and relocations, `-x` for bytes);
Python 3.14 standard library. Nothing was written under `/lib/modules`; no kernel header is installed.

Kernel inputs (GPL, build inputs only, fetched by `tools/real_arm64_build.py` from `raw.githubusercontent.com/torvalds/linux`
into a directory outside the repository, never copied into it): at tags `v6.12` and `v7.3`, `include/linux/export.h`,
`include/linux/export-internal.h`, `scripts/module.lds.S`, `arch/arm64/include/asm/module.lds.h`,
`include/asm-generic/codetag.lds.h`; `scripts/mod/modpost.c` and `arch/{x86,arm64}/Makefile` were read for what modpost prints and
which compiler flags the architectures add (arm64: `-mgeneral-regs-only`, `-fno-asynchronous-unwind-tables`; x86-64:
`-mno-red-zone -mcmodel=kernel`, `-fno-pic`).

## What was built

`tools/real_arm64_build.py OUT_DIR` (refuses an `OUT_DIR` inside the repository) builds 18 objects: tag (`v6.12`, `v7.3`) x target
(arm64 little endian, arm64 big endian, x86-64 as a control) x form:

- `prel32`: `CONFIG_HAVE_ARCH_PREL32_RELOCATIONS` set, as both architectures select it (`.long sym - .`);
- `abs`: it unset, the `.quad sym` form of `export-internal.h` (no real arm64 or x86-64 kernel is built this way; it gives the
  reader's absolute path real relocations, in both byte orders);
- `prel32-fs`: `prel32` compiled with `-ffunction-sections -fdata-sections`, so each value is in its own input section.

For each: `kmk.c` (12 exports of every kind: function, data, `const` data, bss; GPL and plain; with and without a namespace; one
64-byte name; one `module:` namespace on v7.3 through `EXPORT_SYMBOL_FOR_MODULES`, which v6.12 has no macro for, so 11 there),
written with the real `EXPORT_SYMBOL*` macros of the tag, then `kmk.mod.c`, written the way `add_exported_symbols` in
`modpost.c` prints the tables (v6.12: `KSYMTAB_FUNC|DATA(name, "_gpl"|"", "ns")` and `SYMBOL_CRC(name, 0x%08x, "_gpl"|"")`; v7.3:
`KSYMTAB_*(name, "ns")`, `SYMBOL_FLAGS(name, 0x%02x)`, `SYMBOL_CRC(name, 0x%08x)`) including the tag's real
`<linux/export-internal.h>`; both compiled with `clang -O2 -fno-pic` and linked
`ld.lld -r -T module.lds kmk.o kmk.mod.o -o kmk.ko`, `module.lds` being `scripts/module.lds.S` of the tag run through
`clang -E -P`. The CRC words are our own (`0x00000000`, `0x80000000`, `0xdeadbeef`, `0xffffffff`, ...), not genksyms'.

## Ground truth

`llvm-readelf` only (kmodkit is not involved): per `.rela__ksymtab*` relocation, the symbol's section and `st_value` plus the
addend give where a field points; the name and namespace are the NUL-terminated strings of `__ksymtab_strings` there (read with
`llvm-readelf -x`), the CRC is word `i` of `__kcrctab` (`_gpl`) in the object's byte order, the GPL flag is the table (v6.12) or
bit 0 of byte `i` of `__kflagstab` (v7.3). The build step refuses to write the truth if it disagrees with what the generator meant
to emit (name set, namespace, CRC, GPL, value section) or if a value does not equal the module's own global symbol (section and
`st_value`, from `.symtab`). `tests/real_arm64.rs` (`#[ignore]`d; `KMODKIT_REAL_TRUTH=<OUT_DIR>`) then compares
`Module::exports` entry for entry (order, name, namespace, CRC, GPL, value section name and offset) and the entry layout. Objects
and truth are not committed.

## What matched

| | |
|---|---|
| objects | 18 (6 per target): v6.12 x 9, v7.3 x 9 |
| exports compared | 207 (11 x 9 + 12 x 9), name, namespace, CRC, GPL, value section and offset |
| differences | 0 |
| `Exports::layout` | `Prel32Ns` for `prel32` and `prel32-fs`, `AbsoluteNs` for `abs`, every target |
| `ignored_gpl_tables` | false on all (v7.3 objects have no `_gpl` table) |
| the test can fail | one CRC of a copy of the truth changed: the test names the object and entry |

Relocation types a real toolchain emitted in the export tables, counted by `llvm-readelf -r`, all handled with no change:

| target | `prel32` form | `abs` form |
|---|---|---|
| arm64 LE and BE | `R_AARCH64_PREL32` (261) only | `R_AARCH64_ABS64` (257) only |
| x86-64 | `R_X86_64_PC32` (2) only | `R_X86_64_64` (1) only |

Shapes seen (all three entry fields are relocated in every entry; the entry is 12 bytes in `prel32`, 24 in `abs`; `.rela` entry
size 24; `__ksymtab` alignment 8 on v7.3 from the script, 4 or 8 on v6.12 from the input sections):

- **Value fields** target a named `GLOBAL` symbol (`STT_FUNC` or `STT_OBJECT`) of the module with addend 0, never a section
  symbol: 5 functions and 6 objects on v6.12, 6 and 6 on v7.3, in every object.
- **Name and namespace fields** target the `STT_SECTION` symbol of `__ksymtab_strings` plus an addend, not the named local
  `__kstrtab_<name>` symbols that GNU ld leaves in real 6.6 x86-64 modules (docs/real-exports.md). `ld.lld -r` merges the
  `"aMS"` string section even in a relocatable link: duplicate strings are shared (the empty namespace is one byte for every entry,
  the two `KMK_NS` entries share a string), the strings are reordered, and the addends are offsets into the merged section. This
  is the shape the reader's `string` path handles; no change was needed.
- **Mapping symbols** (`$x`, `$d`) are in `.symtab` of every arm64 object (30 to 52 of 104 to 131 symbols), none of them
  referenced by an export table, and none confuses the reader; x86-64 has none.
- `ld.lld` keeps the relocations in input-section order, not in table order, since entries are sorted by `SORT(___ksymtab+*)`:
  the reader orders by offset and this was never a problem.
- v7.3: one `__ksymtab`, `__kcrctab` and `__kflagstab` (one byte per entry, 0 or 1; `0x01` for the `GPL` entries), and
  `.text`, `.data`, `.rodata`, `.bss` merged by the script, including with `-ffunction-sections`. v6.12 with `-fdata-sections`
  leaves `.text.<name>`, `.data.<name>` and the rest as separate sections, and the value then points into those
  (`Value::Section.index` differs per entry); both match.
- Big endian: `llvm-readelf -x` shows CRC words as they are in the file; the truth reads them big-endian for `aarch64_be` and
  the reader agrees (`0xdeadbeef` was chosen so that a byte swap cannot match).

## Bugs and surprises

No kmodkit bug was found; no source change was needed. The one surprise is the string-section shape above (section symbol plus
addend into a merged `__ksymtab_strings`), which differs from the real 6.6 modules but is a form the reader supports.

## What was stubbed

`linux/compiler.h` (`__ADDRESSABLE` as a static pointer in `.discard.addressable`, `__used`), `linux/linkage.h` (`ASM_NL` as `;`),
`linux/stringify.h`, `linux/types.h` (empty), and `asm/module.lds.h` for x86-64 (empty; `asm-generic/module.lds.h` is). The
`__MODULE_INFO` of the source is one `name=kmk` string in `.modinfo`, so `Module::parse` accepts the file. There is no
`.gnu.linkonce.this_module`, `__versions` or `vermagic`; no kernel `Kconfig` header was available, so `CONFIG_64BIT` and
`CONFIG_HAVE_ARCH_PREL32_RELOCATIONS` are `-D` flags.

## What this does not prove

- These are clang and `ld.lld` objects from our own stubbed sources, not a distribution's arm64 kernel build. A gcc-built and
  GNU ld-linked arm64 module may differ (named local `__kstrtab_` symbols, section-symbol or named-symbol value targets, `.rela`
  order, extra sections such as `.plt` or `.init.plt` placeholders from the arm64 script, mapping-symbol placement).
- `modpost` was not run: the `.mod.c` is a copy of what its source prints, not its output, and the CRCs are not genksyms'. The
  `.export_symbol` records the macros emit are discarded by the script and were not used.
- Only the export tables are covered; `this-module.name` at the arm64 `struct module` offset, `__versions` and `vermagic` of an
  arm64 module are not (no `struct module` header, so a stub would only repeat our own claim); ELF32 is not covered.
- It is not the kernel loader: no module was loaded, and the v7.3 tables were not checked against `find_module_sections`.
- `abs` objects do not occur on real arm64 or x86-64 kernels; they test the reader, not a kernel.
- The tags are `v6.12` and `v7.3` only; v7.1 and v7.2 were not built, and the `KSYM_FLAG_*` set other than bit 0 was not exercised.
- One fixed set of exports and one compiler: no `EXPORT_SYMBOL` of an absolute, weak or undefined-in-module symbol.
