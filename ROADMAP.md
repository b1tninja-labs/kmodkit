# kmodkit roadmap: the obligation matrix and the open decisions

Written 2026-12-05 (M0), first slice built the same day. `kmodkit` is a Rust library crate: a read-only, sans-I/O reader for
Linux loadable kernel modules (`.ko`). `PLAN.md` holds the scope, `docs/sources.md` the source spine (kernel tags and kmod
tags, with the version boundaries), `docs/facts-modules.md` the layout facts the rows cite. Rows are
`Status | Obligation | Anchor | Test`, the grammar `projecthub sync` reads for Rust projects; the row id leads the Obligation
cell and the milestone closes it. A row is `[ok]` only when its tests exist, pass, and were shown to fail once when the
behaviour was broken (the mutation record at the end). Tests of unbuilt rows are `#[ignore]` stubs in `tests/blocked.rs` whose
reason names the row id; they are filled in when the row is built and never deleted.

Each Obligation carries one tag:

- `[parse]` reads a documented header or table. The source states the layout; the test is a synthetic module built from it
  by an emitter that shares no code with the reader (`tests/common/mod.rs`).
- `[heuristic]` is a search, not a parse. It follows the three-way validation of the `vmlinuxkit` repository's `ROADMAP.md` ("How a heuristic
  is validated"): an independent emitter, real ground truth, negative controls. It stays `[open]` until a real input ran.
- `[real input]` cannot be closed without a file the owner supplies (below).
- `[blocked]` waits for a source that is not in the corpus.

## Milestones

| Milestone | Ends with | Rows |
|---|---|---|
| M0 (done 2026-12-05) | Sources found and recorded, version boundaries pinned, facts written, roadmap and plan written | none |
| M1 (done 2026-12-05) | The module file read: ELF sections, `.modinfo`, `__versions`, extended versions, signature trailer | `elf.*`, `modinfo.*`, `versions.*`, `sig.*`, `module.*` |
| M2 (done 2026-12-05) | Compressed modules identified; `Module.symvers` and the import/export CRC comparison; the `depmod` text files | `compress.*`, `symvers.*`, `crc.*`, `vermagic.*`, `index.*` |
| M3 | Exported symbols of a `.ko` (done 2026-12-13, x86-64 and arm64; checked on 924 real x86-64 modules 2026-12-16) and the module name | `exports.*`, `this-module.*` |
| M4 | Real modules: every `real.*` row | `real.*` |
| M5 | Later: `modules.builtin.modinfo`, the `.bin` indexes (both done 2026-12-13), a command-line tool | `modinfo.builtin`, `builtin.*`, `index.bin*`, `index.wild`, `cli.*` |

## Owner decisions

| # | Decision | State |
|---|---|---|
| D1 | ELF reading: depend on `elfreader` by path, or a small reader in this crate | **Decided in this crate** (`src/elf.rs`, and from 2026-12-13 `src/symtab.rs` for `.symtab` and `SHT_RELA`), as `vmlinuxkit` did. `elfreader` is `publish = false` (a path dependency stops this crate being publishable). The revisit that M3 called for: the export rows need one symbol table and one relocation form, `ELFCLASS64` only. Revisit again when `elfreader` is published |
| D2 | Decompressors | Caller-supplied trait only (`compress.seam`), the same decision as `vmlinuxkit` D2 |
| D3 | Name | `kmodkit`, free on crates.io on 2026-12-05 (`projecthub shells names kmodkit --crates`), not within one keystroke of a live name that the check lists; 0.1.0 was published on 2026-12-05 |
| D4 | Who owns the ksymtab/kcrctab facts | `vmlinuxkit` (`docs/facts-kallsyms.md` §2). This crate states only what differs in a relocatable object and records the v5.19 and v7.1 boundaries it found (`docs/sources.md`); the coordinator should relay them |
| D5 | Whether the psABI documents for x86-64 and AArch64 relocations may be fetched into the corpus | **Closed** 2026-12-13: both are in the owner's `primarysource` ELF corpus (pinned 2026-12-05) and are cited in `docs/sources.md` |

## How the CRC explanation is validated

`crc.explain` follows `check_version`, whose outcomes are in `docs/facts-modules.md` §4. The synthetic leg proves the code matches
that description. The real leg (`real.versions`) needs a distribution `.ko` and the `Module.symvers` of the kernel it was built
for, then a second, mismatching `Module.symvers` (another point release of the same distribution) where the loader's own message
is the ground truth. Negative controls: a name that is not exported, a repeated import, a CRC word wider than 32 bits.

## Real inputs needed from the owner

None were downloaded; the tests build their modules in code. Each is a file the owner supplies or approves downloading.

| Id | Input | Closes |
|---|---|---|
| R1 | One distribution `.ko` (uncompressed, an in-tree driver with imports and one `EXPORT_SYMBOL`) with the **exact** `Module.symvers` of its kernel (the distribution's `-devel` or `linux-headers` package), plus `modinfo(8)` output for it | `real.modinfo`, `real.versions`, `exports.real` |
| R2 | A second `.ko` that exports symbols and one built for a different architecture (arm64), with its `Module.symvers`; a compiled `.ko` so `struct module` offsets can be checked | `this-module.name`, `exports.real` |
| R3 | A signed `.ko` (a distribution that signs: Fedora, Ubuntu, Debian) | `real.sig` |
| R4 | The same module as `.ko.xz`, `.ko.zst` and `.ko.gz` (Arch: zst; Fedora: xz; some: gz) and the decompressor supplied by the test | `real.compressed` |
| R5 | A real `modules.dep`, `modules.alias`, `modules.symbols` from `/lib/modules/<release>/`, their `.bin` forms, `modules.builtin` and `modules.builtin.modinfo` | `real.index` |
| R6 | A mismatch pair: the same module and two `Module.symvers` of different builds where the loader reports "disagrees about version of symbol"; the loader message (`dmesg`) | `real.versions` |
| R7 | A kernel at v7.1 or later (no `__ksymtab_gpl`, `__kflagstab`) with a module built for it | `exports.kflags` |

## Obligations

| Status | Obligation | Anchor | Test |
|---|---|---|---|
| [ok] | `elf.header`: [parse] Class, byte order, `e_type`, `e_machine` from `e_ident` and the header at the derived offsets, all four class/endian combinations; a bad magic, class or data byte is refused with a typed error (M1) | docs/facts-modules.md §1; elfreader E2, E7 | `elf::elf_header` |
| [ok] | `elf.sections`: [parse] Every section header, names through the section-name table, section bytes checked against the file, `SHT_NOBITS` without bytes, lookup by exact name; the `e_shnum` and `e_shstrndx` escapes (M1) | elfreader E6, E9, E10, E12, E17 | `elf::elf_sections` |
| [ok] | `elf.hostile`: [parse] Truncation at every length and byte changes everywhere return a value, a section count past 65 536 (also through the escape) is refused before it sizes an allocation, a section range outside the file errors only when its bytes are asked for, `e_shstrndx` beyond the table and a header size too small are refused (M1) | AGENTS.md invariants | `elf::elf_hostile` |
| [ok] | `modinfo.parse`: [parse] `.modinfo` split into `tag=value` the way `module_next_tag_pair` walks it: strings end at a NUL, runs of NULs between them are skipped, the key ends at the first `=`, keys repeat, a string without `=` is counted, an unterminated last string is accepted and flagged (M1) | docs/facts-modules.md §2; main.c `module_next_tag_pair`, `get_next_modinfo` @ v6.12 | `modinfo::modinfo_parse` |
| [ok] | `modinfo.typed`: [parse] Accessors for `name`, `license`, `vermagic`, `depends` (comma split, empty parts dropped), `alias`, `srcversion`, `retpoline`, `import_ns` and `intree` (presence only, as the loader tests it); non-UTF-8 values stay available as bytes (M1) | docs/facts-modules.md §2 | `modinfo::modinfo_typed` |
| [ok] | `modinfo.hostile`: [parse] More than 2^20 strings is refused, every prefix and arbitrary bytes parse without panic (M1) | AGENTS.md invariants | `modinfo::modinfo_hostile` |
| [ok] | `versions.basic`: [parse] `__versions` entries: 64 bytes each, a `crc` word of 4 (ELF32) or 8 (ELF64) bytes in the file's byte order, then a NUL-terminated name in the remaining 60 or 56 bytes; a CRC word wider than 32 bits is kept as such, a name with no NUL is flagged, trailing bytes are counted (M1) | docs/facts-modules.md §4; module.h `struct modversion_info` v4.19 to v7.3 | `versions::versions_basic` |
| [ok] | `versions.extended`: [parse] `__version_ext_crcs` (`u32[]`) and `__version_ext_names` (NUL-separated) paired as the loader's validity check pairs them: more CRCs than names is an error, extra names are ignored (v6.14 on) (M1) | docs/facts-modules.md §4; main.c `elf_validity_cache_index_versions` @ v7.3 | `versions::versions_extended` |
| [ok] | `versions.hostile`: [parse] Entry counts above 2^20 are refused, short and garbage tables parse without panic (M1) | AGENTS.md invariants | `versions::versions_hostile` |
| [ok] | `sig.trailer`: [parse] A trailer is found when the file ends with the 28-byte marker: `[signed bytes][signature data][12-byte info block][marker]`, `sig_len` big-endian regardless of the ELF's order; the signed length and signature range are returned; unsigned and short files give `None` (M1) | docs/facts-modules.md §6; module_signature.h v5.4 to v7.3, signing.c `module_sig_check` v6.12 | `sig::sig_trailer` |
| [ok] | `sig.check`: [parse] The info block's violations as `mod_check_sig` lists them: `id_type` other than PKCS#7 (2), a non-zero `algo`, `hash`, `signer_len`, `key_id_len` or pad byte. Reported, not refused; this crate never verifies a signature (M1) | docs/facts-modules.md §6; module_signature.c v6.12 | `sig::sig_check` |
| [ok] | `sig.hostile`: [parse] A marker with no room for the info block, `sig_len` that leaves no signed bytes (the kernel's `>=`), huge lengths, and every truncation are refused or `None`, never a panic (M1) | AGENTS.md invariants | `sig::sig_hostile` |
| [ok] | `module.open`: [parse] One call opens a `.ko`: trailer split off, ELF read from the signed bytes, `ET_REL` required, one `.modinfo` and one of each version section enforced as the loader does, `.modinfo`, `__versions` and the extended pair read, non-fatal findings as `Warning`s (M1) | docs/facts-modules.md §1; main.c `elf_validity_cache_sections` v6.12 | `module::module_open` |
| [ok] | `module.hostile`: [parse] Truncations and thousands of byte mutations of signed modules in all four class/endian forms never panic (M1) | AGENTS.md invariants | `module::module_hostile` |
| [ok] | `compress.sniff`: [parse] gzip `1F 8B`, xz `FD 37 7A 58 5A 00`, zstd `28 B5 2F FD` by leading bytes, and the suffix names `.gz`, `.xz`, `.zst`; near misses, short input and a plain ELF give none (M2) | docs/facts-modules.md §8; kmod libkmod-file.c v34.4; Makefile.modinst v6.12; RFC1952 §2.3.1 | `compress::compress_sniff` |
| [ok] | `compress.seam`: [parse] `Decompressor` trait the caller implements; `plain_module` returns an uncompressed file borrowed, hands a compressed one to the decompressor with the sniffed format, and rechecks the output against the cap. No decompressor ships (D2) (M2) | docs/facts-modules.md §8 | `compress::compress_seam` |
| [ok] | `symvers.parse`: [parse] `Module.symvers` lines `0x%08x TAB symbol TAB module TAB EXPORT_SYMBOL[_GPL] TAB namespace`: CRC, module (`vmlinux` for the kernel), GPL flag, namespace; lookup by name; a line missing fields, with an empty symbol or module or a CRC that is not 32-bit hex is refused with its number; an unknown export kind is listed and skipped as `modpost` does (M2) | docs/facts-modules.md §7; modpost.c `write_dump`, `read_dump` v6.5, v6.12, v7.3 | `symvers::symvers_parse` |
| [ok] | `crc.explain`: [parse] A module's imports compared with an export list, judged by the first table entry of each name as `check_version` does: match, mismatch (the message "disagrees about version of symbol" and both CRCs), not exported, repeated imports counted, ambiguous exports flagged, a CRC word wider than 32 bits a mismatch (M2) | docs/facts-modules.md §4, §10; version.c `check_version` v6.12 | `crc::crc_explain` |
| [ok] | `vermagic.same`: [parse] `same_magic`: with CRCs present the first space-delimited word (the release) of both strings is skipped, otherwise the strings must be equal (M2) | docs/facts-modules.md §4; version.c `same_magic` v6.12 | `crc::vermagic_same` |
| [ok] | `index.dep`: [parse] `modules.dep` text: `path:` then ` dep` per dependency; blank lines skipped; a line without `:` or with an empty path refused with its number (M2) | docs/facts-modules.md §9; depmod.c `output_deps` v34.4 | `index::index_dep` |
| [ok] | `index.alias`: [parse] `modules.alias` text: `alias <pattern> <module>`, `#` comments skipped, anything else refused with its number (M2) | docs/facts-modules.md §9; depmod.c `output_aliases` v34.4 | `index::index_alias` |
| [ok] | `index.symbols`: [parse] `modules.symbols` text: `alias symbol:<name> <module>`; a pattern without the prefix refused (M2) | docs/facts-modules.md §9; depmod.c `output_symbols` v34.4 | `index::index_symbols` |
| [ok] | `this-module.name`: [real input] The module name at `3 * word` bytes into `.gnu.linkonce.this_module` (state, then a two-word `list_head`, then `name[64 - word]`), `Module::this_module_name`. Read on all 924 real modules of a 6.6.87.2 x86-64 kernel and equal to `modinfo -F name`; the 32-bit word of 4 is derived only, not seen on a real file (R2, partly) (M3) | docs/facts-modules.md §3; docs/real-exports.md | `real_exports::this_module_name_synthetic`, ignored `real_exports::exports_and_name_real` |
| [ok] | `exports.names`: [parse] Names, namespaces, GPL flag (from the table) and values of a `.ko`'s `__ksymtab` and `__ksymtab_gpl`, each field through its `SHT_RELA` entry and symbol, PREL32 and absolute, 2 and 3 fields, x86-64 and arm64 (both byte orders); other machines `Unsupported` (M3) | docs/facts-modules.md §5; vmlinuxkit facts-kallsyms §2.2; psABI AMD64 §4.4.1; AAELF64 §5.7.5 | `exports::exports_names` |
| [ok] | `exports.crc`: [parse] The literal CRC words of `__kcrctab` and `__kcrctab_gpl` (v5.19 on) paired with the entries by index, in the file's byte order; a table of the wrong size is refused (M3) | docs/facts-modules.md §5 | `exports::exports_crc` |
| [ok] | `exports.legacy-crc`: [parse] Before v5.19 the word is a 32-bit `S + A` relocation against the absolute symbol `__crc_<sym>`; a weak undefined one gives no CRC (M3) | docs/facts-modules.md §5; vmlinuxkit facts-kallsyms §2.4; gABI §4.symtab | `exports::exports_legacy_crc` |
| [ok] | `exports.kflags`: [parse] v7.1 and later: the GPL-only bit from `__kflagstab` (`KSYM_FLAG_GPL_ONLY` = 1 << 0), one byte per entry; `_gpl` tables beside it ignored and reported (M3) | docs/facts-modules.md §5; export-internal.h, module.lds.S, main.c v7.3 | `exports::exports_kflags` |
| [ok] | `exports.hostile`: [parse] Relocations, symbols, strings and tables that disagree are typed errors (other relocation types, `SHT_REL`, two entries for a place, indexes and targets out of range, long or unterminated names, ambiguous shapes); truncations and byte and section mutations never panic and finish (M3) | AGENTS.md invariants; gABI §4.symtab, §4.reloc | `exports::exports_relocations`, `exports::exports_symbols`, `exports::exports_tables`, `exports::exports_hostile` |
| [open] | `exports.real`: [real input] The exports of a real `.ko` equal the `Module.symvers` lines of its build, name, CRC, GPL flag and namespace (R1, R2) (M4). Part done: 924 real 6.6.87.2 x86-64 modules, 6451 exports, names, namespaces (153), CRCs and GPL flags equal kmod 34.4 and binutils, 0 differences (no `Module.symvers` exists for that kernel; `modprobe --show-exports` gives CRC 0 there). The export `value`s are done too (all 6 451 point where `readelf` says: `.text`, `.data`, `.rodata` and others; no real `Absolute` or `Undefined` value exists on this kernel, see docs/real-values.md). Toolchain stand-in for the rest: 18 objects built with clang and `ld.lld -r` from the real `export.h`, `export-internal.h` and `module.lds.S` of v6.12 and v7.3 (arm64 LE and BE, x86-64, `__kflagstab` form), 207 exports, 0 differences (docs/real-arm64.md; clang-built, our own CRCs, stubbed headers). Open: a distribution arm64 or v7.1 module, a `Module.symvers`, ELF32 | docs/facts-modules.md §5, §7; docs/real-exports.md | ignored `real_exports::exports_and_name_real`, `real_values::*`, `real_arm64::exports_real_arm64`; `blocked::exports_real` |
| [ok] | `index.bin`: [parse] `modules.*.bin`: magic, major version 2 (any minor), the root word, prefix, child and value parts of a node, and the exact-key lookup with the values in stored order (M5) | docs/facts-modules.md §12; libkmod-index.c, depmod.c v34.4 | `index_bin::index_bin` |
| [ok] | `index.wild`: [parse] The wildcard lookup: stored keys as `fnmatch` patterns from their first `*`, `?` or `[`, every match returned in priority order; `normalize_alias` spells a query as `depmod` spells a key (M5) | docs/facts-modules.md §12; POSIX.1-2024 XCU §2.14 | `index_bin::index_wild` |
| [ok] | `index.bin-hostile`: [parse] Offsets, child ranges, strings and counts are checked; node visits, pattern length (hence depth) and work are capped, so cycles and shared subtrees end in an error; truncations and mutations never panic (M5) | AGENTS.md invariants | `index_bin::index_bin_hostile`, `index_bin::index_bin_cycles` |
| [ok] | `modinfo.builtin`: [parse] `modules.builtin.modinfo`: `module.tag=value` strings split at the first `.` and `=`, one module's strings read as a `ModInfo`, strings lacking a part counted (M5) | docs/facts-modules.md §11; Makefile.vmlinux_o v6.12, libkmod-builtin.c v34.4 | `builtin::modinfo_builtin` |
| [ok] | `builtin.list`: [parse] `modules.builtin` paths, a line not starting with a letter refused with its number, and the module name of a path (M5) | docs/facts-modules.md §11; depmod.c `output_builtin_bin` v34.4 | `builtin::builtin_list` |
| [ok] | `builtin.hostile`: [parse] More than 2^20 strings is refused; truncations and mutations never panic (M5) | AGENTS.md invariants | `builtin::builtin_hostile` |
| [ok] | `real.modinfo`: [real input] A distribution `.ko` read field for field against `modinfo(8)`: 924 real 6.6.87.2 x86-64 unsigned modules, 22 348 `.modinfo` entries byte for byte, 0 differences (R1 without a `Module.symvers`; one kernel, one distribution) (M4) | inputs R1; docs/real-modinfo.md | ignored `real_modinfo::real_modinfo` |
| [open] | `real.versions`: [real input] A real module's `__versions` explained against its `Module.symvers`, and against a mismatching one where the loader's own message is the ground truth (R1, R6) (M4). Part done: 59 324 imports equal `modprobe --dump-modversions`; `explain` against a table of the modules' own exports gives Match on 7 428 imports and flags a flipped CRC on 422 modules. Open: the 51 896 imports exported by vmlinux (no CRC source), a real build pair and the loader's message (R6) | inputs R1, R6; docs/real-modinfo.md | ignored `real_modinfo::real_modinfo`; `blocked::real_versions` |
| [ok] | `real.sig`: [real input] A real signed module's trailer reads, and its signed length is what `sign-file` hashed: 20 real modules (5 440 B to 18.3 MB) signed by `sign-file.c` itself (v6.12 and v7.3, RSA sha256/sha512, EC sha384/sha512; 100 files), 0 differences; the signed bytes equal the unsigned module, OpenSSL verifies the CMS over them and fails over one byte more or less; 111 corrupted files agree with the kernel's own `mod_check_sig` compiled unmodified. Our own throwaway key, not a distribution's signing flow or chain; kmodkit verifies nothing (R3, partly) (M4) | inputs R3; docs/real-sig.md | ignored `real_sig::real_sig`; `real_sig_regress` |
| [ok] | `real.compressed`: [real input] Real `.ko.xz`, `.ko.zst` and `.ko.gz` are sniffed and decompress, through a caller's decompressor, to the same ELF: 4 727 variants of all 924 modules made with the kernel's own compression settings (`Makefile.modinst` v6.12/v7.3) plus 29 other settings; sniff right on all, 4 134 kmod-loadable variants byte-identical, a cap one byte short refused on 2 772. Compressed by us with the same tools, not by a distribution's build, and not signed then compressed (R4, partly) (M4) | inputs R4; docs/real-compressed.md | ignored `real_compressed::*`; `compress_shapes` |
| [ok] | `real.index`: [real input] A real `modules.dep`, `modules.alias`, `modules.symbols`, their `.bin` forms, `modules.builtin` (+ `.bin`, `.alias.bin`) and `modules.builtin.modinfo` from one 6.6.87.2 kernel: 0 refused lines, 54 388 alias lookups, 12 135 symbol lookups and 435 built-in lookups equal libkmod's answers, order included. One kernel; no compressed paths, `updates`, `depmod.d` overrides or distribution other than Arch (R5) (M4) | inputs R5; docs/real-index.md | ignored `real_index::*` |
| [ok] | `index.softdep`: [parse] `modules.softdep` text: `softdep <module>` and words, split at `pre:` and `post:`, bare words kept apart, `#` and blank lines skipped, anything else refused with its number. The format is observed, not described (unconfirmed) | docs/facts-modules.md §13; docs/sources.md "Soft dependencies" | `plan::softdep_text` |
| [ok] | `plan.order`: [parse] Names (`-` and `_` alike), built-ins and unknown requests; the closure over `modules.dep` lines with every module after what its line lists, whatever the order within it; a cycle refused; soft dependencies added, ordered where that contradicts nothing, missing ones reported | docs/facts-modules.md §9, §13 | `plan::plan_load_order`, `plan::plan_builtin_and_unknown`, `plan::plan_softdeps`, `plan::plan_softdep_against_dependencies`, `plan::plan_cycle` |
| [ok] | `plan.alias`: [parse] A device's alias string against the `modules.alias` patterns, normalised on both sides; every match counts; a match that names neither a module nor a built-in is refused | docs/facts-modules.md §12, §13 | `plan::plan_modalias` |
| [ok] | `plan.hostile`: [parse] Paths that leave the folder, duplicate names, dependencies without a line, caps on modules, requests, soft dependencies and matching work; no recursion; no unbounded backtracking | AGENTS.md invariants | `plan::plan_refusals`, `plan::plan_hostile` |
| [ok] | `cli.info-json`: [parse] `kmodkit info --json FILE...`: one line a file, escaped and bounded, a refusal per file with exit 1, usage 2 | `initrdkit` `docs/creation.md`, "The command contract" | `cli_json::cli_info_json`, `cli_json::cli_info_json_name_from_struct_module`, `cli_json::cli_info_json_refusals`, `cli_json::cli_info_json_line_is_bounded`, `cli_json::cli_json_usage` |
| [ok] | `cli.plan-json`: [parse] `kmodkit plan --json --dir DIR`: reads only the five index files, regular files of at most 32 MiB, `modules.dep` required | `initrdkit` `docs/creation.md`, "The command contract" | `cli_json::cli_plan_json`, `cli_json::cli_plan_json_only_dep_is_needed`, `cli_json::cli_plan_json_refusals`, `cli_json::cli_plan_json_line_is_bounded` |
| [ok] | `plan.builtin-modinfo`: [parse] `alias=` of `modules.builtin.modinfo` put a device string in `builtin`, every module with strings there is built in, `builtin_firmware` lists the firmware of the reported ones only; junk, non-UTF-8 and over-cap files refused | docs/facts-modules.md §11, §13; `initrdkit` `docs/creation.md` | `plan::plan_builtin_modinfo`, `plan::plan_builtin_modinfo_hostile`, `cli_json::cli_plan_json_builtin_modinfo`; ignored `real_builtin::real_builtin_plan` |
| [ok] | `plan.bounds`: [parse] The matching budget covers every pattern tried; caps on `modules.builtin` lines and `modules.softdep` words; short error messages; `info --json` scalars inside the line bound | AGENTS.md invariants | `plan::plan_caps`, `cli_json::cli_info_json_scalars_are_bounded` |

## Mutation record

Every `[ok]` row was checked on 2026-12-05 by changing one thing in the code it tests, running the test target, and reverting.
Result: all 33 mutations were caught. One survived at first (`module.sigstrip`, reading the ELF from the whole file instead
of the signed bytes) and led to the `Module::image` field and an assertion on it; it is caught now. `modinfo.pad` (no longer
skipping NUL runs) made the reader loop forever, so that test target hung and was counted as caught by timeout; the loop is
a real defect class a regression would reintroduce, but the failure mode of that mutation is a hang, not an assertion.

| Row | Mutations (each caught) |
|---|---|
| `elf.header`, `elf.sections`, `elf.hostile` | `e_type` read from the `e_machine` offset; ELF64 `e_shoff` from the wrong offset; `SHT_NOBITS` read as bytes; section-count cap removed; `sh_name` read from the wrong offset |
| `modinfo.*` | NUL runs not skipped (hang); key match by prefix; string cap removed; `intree` tested by value instead of presence |
| `versions.*` | entry size 60; 32-bit `crc` word read as 8 bytes; extended CRC altered; unterminated flag dropped |
| `sig.*` | `sig_len` read little-endian; `>=` turned into `>`; PKCS#7 type test disabled; pad bytes unchecked; marker check disabled |
| `compress.*` | xz magic shortened; output cap check removed; zstd magic changed |
| `symvers.*`, `crc.*`, `vermagic.same` | GPL kind inverted; unknown kind not skipped; CRC parsed in base 17; CRC compared as 32 bits; repeated imports not shadowed; `same_magic` inverted |
| `index.*` | `:` separator changed; `symbol:` prefix changed; `#` comments not skipped |
| `module.*` | `ET_REL` check disabled; duplicate `.modinfo` allowed; signature trailer not stripped before the ELF read |
| `exports.names` | addend dropped from a section target and from an absolute one; `STN_UNDEF` read as an entry; undefined symbol read as absolute; empty namespace kept; namespace never read; `_gpl` table not GPL; three-field layout reported as two; nonzero unrelocated namespace accepted; value allowed to point at a string; x86-64 `PC32` and `64` numbers, AArch64 `ABS64`, `PREL32` and NONE 256 changed; big-endian x86-64 and ELF32 AArch64 accepted; `ET_REL` check disabled; section name matched by prefix |
| `exports.crc` | CRC index stuck at 0; size pairing loosened; word read little-endian; `__kcrctab_gpl` not looked up; CRCs without names accepted |
| `exports.legacy-crc` | relocation ignored; addend dropped; weak gives 0; strong undefined accepted; wide value truncated; type unchecked; section symbol accepted; misaligned relocation accepted |
| `exports.kflags` | flags ignored; any bit taken as GPL; `_gpl` tables read beside `__kflagstab`; ignored tables not reported; length pairing loosened |
| `exports.hostile` | NONE not skipped; duplicate place, second relocation section, `SHT_REL`, odd section size, mixed types and off-field offsets accepted; `SHN_XINDEX` not followed; symbol table type, reserved index, section index and target bounds unchecked; name cap, empty name, unterminated name, any section as strings, duplicate table, differing layouts and `_unused` tables accepted |

The export rows were checked on 2026-12-13: 56 mutations, each run alone against `tests/exports.rs` under a timeout. 55 were
caught at once. One survived (the addend of an absolute value symbol was dropped); an assertion was added to
`exports_symbols` and it is caught now. The export emitter was also compared, outside the repository, with x86-64 objects
assembled by `rustc`'s LLVM and merged by `rust-lld -r` with a linker script like `module.lds.S` (PREL32 and absolute
entries, literal and `__crc_` CRCs): the reader gave the expected names, namespaces, CRCs and GPL flags. That is not a real
`.ko`; `exports.real` stayed open until the real-module run below.

The `modules.builtin` and `.bin` rows were checked the same way on 2026-12-13: 60 mutations, each caught by a failing test,
three of them in the string splitter `modinfo.parse` now shares with `modinfo.builtin`.

| Row | Mutations (each caught) |
|---|---|
| `modinfo.builtin` | empty module name accepted; split at the last dot; module matched by prefix; names not deduplicated; wrong counter; unterminated tail not flagged; NUL runs not skipped |
| `builtin.list`, `builtin.hostile` | blank line kept; non-letter line accepted; line number off by one; dash kept; name cut at the last dot; directory kept; string cap removed |
| `index.bin` | other magic; newer major accepted; minor version wrong; flag bits swapped; child word little-endian; only the first value; priority byte order; prefix not compared; values of a partial match returned |
| `index.wild` | `?` or `[` not a wildcard; exact key dropped; results unsorted; literal ahead of a wildcard not compared; wildcard key byte reported twice; no `*` backtracking; `?` literal; no backslash escape; `!` or `^` not negating; leading `]` closes; range end ignored; unclosed `[` not literal; trailing `*` needs a byte; class syntax accepted; `normalize_alias`: dash replaced in brackets, stray `]` or `[` accepted, cap off by one |
| `index.bin-hostile` | offset into the header or past the end accepted; reversed child range or child byte 128 accepted; prefix, value, match, `get` key or `search` key cap removed; pattern length, node or work cap removed; matching steps not charged; pattern subtree not walked or not rewound |
| review fixes 2 (2026-12-16) | equal priorities not reversed; wildcard key byte not followed as an edge; a value reached twice kept twice; children visited high byte first; string-scan work cap removed |
| review fixes (2026-12-13) | repeated import not shadowed; `SHF_ALLOC` ignored; extended table ignored by `imports`; alias split at the first space; `parse_symbols` line number counts aliases only; v4.19 or v5.4 `Module.symvers` order refused |

The JSON and plan rows were checked on 2027-01-01: 30 mutations of `src/plan.rs`, `src/json.rs` and `parse_softdep`,
each caught by a failing test. One survived at first (the asked-for alias string not normalised) and
`plan_modalias` was given the case that catches it.

## What `vmlinuxkit` should be told

Two facts it owns that this crate's source reading found are out of step with its `docs/facts-kallsyms.md` §2.4 to §2.5:
(1) `SYMBOL_CRC` (the CRC as a literal in `___kcrctab`) is already in `modpost.c` at **v5.19**, while
`KSYMTAB_*` emission moved to modpost at v6.5; (2) from **v7.1** there is no `___ksymtab_gpl` / `___kcrctab_gpl` input section and a
`___kflagstab+NAME` byte per symbol carries `KSYM_FLAG_GPL_ONLY` (`1 << 0`), so a v7.1 `vmlinux` has `__kflagstab` and no `_gpl`
tables. Details and evidence: `docs/sources.md`, "Version boundaries found".

The built-in rows were checked on 2027-01-01 with 15 mutations of `src/plan.rs` and `src/json.rs`, each caught by a
failing test. The check that refuses an over-long value before copying it only limits memory and no test can tell.

`real_builtin_plan` was run on 2027-01-01 against the two built-in files of one Fedora 6.19.10 x86-64 kernel, read in
place: a string made from each of 2367 `alias=` patterns (1448 `pci:`) was reported under its module, and the 5
`firmware=` names came back. That folder has no `modules.dep`, and nothing was compared with `modprobe`.

## Real module folders for `plan` and `info --json` (2027-01-01)

Read in place, not copied or committed: 22 Alpine module folders (kernels 4.4 to 7.3, several architectures) on the
development machine. Every module of every folder planned by name: no refusal, and each load order puts every module after
everything its `modules.dep` line lists. 200 alias strings a folder, made from its own patterns, all resolved. In the 12
folders with uncompressed modules, `info --json` read 17 532 modules with no refusal and its `softdep` values equal
`modules.softdep`. The folders had been unpacked on a case-insensitive file system, so pairs such as `xt_rateest` and
`xt_RATEEST` hold one file; those are the only names that differ from the file name. Nothing was compared with
`modprobe`'s own answer, which no tool here gives.

## Real-module runs (2026-12-16)

One kernel: Arch WSL2 6.6.87.2-microsoft-standard-WSL2, x86-64, 924 unsigned in-tree modules, kmod 34.4. Ground truth is
kmod and binutils, not the kernel's loader. Each test is `#[ignore]`d and needs `KMODKIT_REAL_KERNEL_DIR` and
`KMODKIT_REAL_TRUTH` (the directory its `tools/real_truth_*.py` wrote, outside the repository); `docs/real-*.md` say how.
No kmodkit bug was found by any of the three runs. Weak spots they recorded: removing the final `reverse` in `Index::search`
is not caught by the real files (real ties are between aliases of one module), only by `index_wild_order`; the `explain`
mismatch is a table CRC flipped by the test, not a real build pair. Still without any real input: `real.sig` (R3), `real.compressed`
(R4), arm64, ELF32, big-endian, v7.1 `__kflagstab` (R7), namespaces in a `Module.symvers`.

Second round (2026-12-19), same kernel: export values against `readelf` (6 451 of 6 451, `tests/real_values.rs`); the `kmodkit`
command over all 924 modules (`info` and `explain` exit codes, no stderr, counts equal kmod's, 422 flipped CRCs each named,
`tools/real_cli_check.py`, `info` 1.1 s for all); signatures made by the unmodified `sign-file.c` (20 modules, 100 signed
files, 111 corrupted); 4 727 compressed variants. One bug found: a file that is only the 28-byte marker was `Truncated`, it is
unsigned for the loader and kmod (`real_sig_regress`). Differences that are not bugs: kmodkit reports every violation where the
kernel stops at the first; kmod is more lenient than the kernel about algo, hash, pad and `signer_len`; kmod refuses zstd of
unknown size and multi-frame zstd, which kmodkit's seam does not care about because the caller decompresses.
Mutations: four of `src/sig.rs` each fail `real_sig`; loosening the cap check in `plain_module` by one byte fails
`compress_shapes::cap_is_exact`. Still without a real input: arm64, ELF32, big-endian, v7.1 `__kflagstab`, a real build pair
for `real.versions` (R6), a distribution-signed or distribution-compressed module.

Third round (2026-12-19): objects built by clang and `ld.lld -r` for arm64 LE, arm64 BE and x86-64 from the kernel's own export
macros at v6.12 and v7.3 (207 exports, 0 differences): arm64 emits `R_AARCH64_PREL32` and, in the absolute form, `R_AARCH64_ABS64`;
with `ld.lld` the name relocations target section symbols plus an addend, where GNU ld builds use named `__kstrtab_` symbols;
both are read. A fresh review of the newest code found three bugs, all fixed with tests: `this_module_name` stopped at byte 64
instead of `2 * word + 64` (a legal 50-character name failed; the real run only had short names), the command panicked on a closed
stdout pipe (now buffered, a broken pipe is not an error), and its size cap trusted `metadata().len()` (now a bounded read).
The release audit's stale text, dead sibling links, MSRV clippy gaps and CI pins were fixed; `Compression`, `Verdict` and
`Violation` are `#[non_exhaustive]`; the command has `--version` and `--help`. Left open on purpose: `Symvers::parse` is stricter
than `modpost`'s `read_dump` about a CRC wider than 32 bits or empty (documented; modpost never writes such a line).

Fourth round (2026-12-25): 72 clang and `ld.lld` objects (v6.12, v6.14, v7.3; ELF32 and ELF64, both byte orders, arm64 included),
each also signed with `sign-file`: `.modinfo`, `__versions`, the extended pair, the name offset (12 for a 4-byte word, 24 for
8) and the signature trailer match `llvm-readelf`, 0 differences (`docs/real-elf32.md`, ignored `tests/real_elf32.rs`). Exports
of an ELF32 or ppc64 module that exports anything stay `Unsupported`. A toolchain stand-in: modpost was not run and no ELF32,
big-endian or arm64 kernel module has been seen.

Fifth round (2026-12-25): libFuzzer in WSL with overflow checks and debug assertions, seeded with real x86-64 modules and depmod
files (about 34 million runs over five targets): no panic or overflow seen. Targeted stress inputs found two amplifications, both
fixed: a 969 KB module with shared export names cost 3.2 s and 325 MB (`MAX_STRING_WORK` is now 8 MiB; 0.12 s and 12 MB), and a
522-byte cyclic index made `Index::search` allocate 44 MB (now 0.4 MB; the test checks the result, not the memory). Not covered:
arm64, 32-bit, big-endian or signed real seeds, and decompression. `Elf::section_name` called on every section of a hostile file
is quadratic by code reading (unmeasured; kmodkit does not do that).

Sixth round (2026-12-27): a second review of the fuzzing fixes found no correctness bug and one gap, now closed (undefined value
symbol names count against `MAX_STRING_WORK`). libFuzzer with arm64, ELF32, big-endian and signed seeds, and the decompression
seam with a fake decompressor (about 6.8 million runs): no panic or overflow. `Elf::section_name` was quadratic as suspected
(66 s on an 8 MiB file) and now computes the name ends once (1.6 ms). Not covered: real decompressors (the crate ships none),
inputs over 96 KiB, distribution arm64 or 32-bit modules.

Seventh round (2026-12-28): `cargo-mutants` 27.1.0 over `src/`, 758 mutants. Before the new tests 631 were caught, 71 missed,
8 timed out and 48 did not compile; after them 675, 26, 9 and 48 (counts assembled from per-file and survivor-only runs, not one
full run of either state). The 26 left are equivalent, exact resource caps, or the command's size limit and broken-pipe guard.
No defect found. A first-time-user pass over the packaged crate fixed README and API documentation; the README examples are now
compiled by the tests (`no_run`).

Re-run on 2027-01-01 at `19e7290` (WSL, release profile): exports, values, modinfo, altered CRCs, the depmod indexes and
compressed variants on the same 924 modules, no difference attributable to kmodkit; signature, arm64 and ELF32 inputs reused
from December. The `plan` and `--json` output was not compared with kmod. 0.1.0 has been on crates.io since 2026-12-05; these
rounds are in no published version until 0.2.0.
