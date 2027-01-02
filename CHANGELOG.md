# Changelog

## 0.1.0 (not yet tagged)

- `plan` reads `modules.builtin.modinfo` (2027-01-01): a device string or name that a built-in serves is in `builtin`
  instead of `unknown`, and the new `builtin_firmware` array lists the firmware of those built-ins. In the library,
  `plan::Texts` has a new field `builtin_modinfo` and `plan::Plan` a new field `builtin_firmware`. Fixed in the same
  pass: the matching budget of `plan` was not checked for patterns whose literal head did not fit; `modules.softdep`
  and `modules.builtin` had no cap of their own; a plan error could quote a string of any length; `info --json` wrote
  `name` and `vermagic` past its line bound and copied an over-long array value before refusing it.
- JSON commands (2027-01-01): `kmodkit info --json FILE...` and `kmodkit plan --json --dir DIR`, for `initrdkit`;
  `plan::plan` (load order from `modules.dep`, `modules.alias`, `modules.builtin`, `modules.softdep`) and
  `index::parse_softdep`. A command line argument that is not Unicode is now a usage error, not a panic.
- M0 (2026-12-05): sources recorded in `docs/sources.md` with kernel tags v4.19, v5.4, v6.4, v6.5, v6.12 and v7.3 and kmod
  v34.4, version boundaries pinned, layout facts in `docs/facts-modules.md`, `ROADMAP.md` (35 rows at that date).
- M1 and M2 (2026-12-05): `Module::parse` (ET_REL ELF, signature trailer split, `.modinfo`, `__versions`, extended versions),
  `ModInfo`, `Versions` and `parse_extended`, `sig::find`, `Compression::sniff` and the `Decompressor` seam, `Symvers`,
  `crc::explain` and `crc::same_magic`, `index::{parse_dep, parse_alias, parse_symbols}`.
- M3 exports (2026-12-13): `Module::exports` / `exports::read` (name, namespace, CRC, GPL flag, value) from
  `.symtab` and `SHT_RELA` of x86-64 and arm64 modules, PREL32 and absolute entries, literal and `__crc_` CRCs,
  `__kflagstab`; `Error::Unsupported`; `kmodkit info` lists exports. Synthetic modules at that date; real ones followed (below).
- M5, in part (2026-12-13): `index_bin` (`modules.*.bin`: exact and wildcard lookup, `normalize_alias`), `builtin`
  (`BuiltinModinfo`, `parse_builtin`, `module_name`).
- Review fixes (2026-12-13): `explain` compares the extended version table when present (`Module::imports`); version
  sections need `SHF_ALLOC`; v4.19 and v5.4 `Module.symvers` orders; alias patterns with spaces; hostile name tables and
  repeated imports no longer cost quadratic time.
- Review of the export and index readers (2026-12-16): `Index::search` orders results as kmod does (ties last found first,
  children before a node's own values) and follows a wildcard byte of the key as an edge; a work cap on export string
  scans. Left as they are: a short `__kcrctab` at v5.19 and `_unused` tables refuse the module; `parse_builtin` and
  corrupt trie offsets refuse where kmod skips; `normalize_alias` refuses 4096 bytes where kmod truncates.
- `Module::parse` on a gzip, xz or zstd file returns `Error::Compressed` with the format, not "bad magic".
- Seventh round (2026-12-28): tests for gaps found by mutation testing; documentation fixes, README examples run as tests.
- Sixth round (2026-12-27): `Elf::section_name` no longer quadratic; undefined symbol names count against the work cap.
- Fifth round (2026-12-25): fuzzed with real seeds; `MAX_STRING_WORK` lowered to 8 MiB and `Index::search` memory bounded.
- Fourth round (2026-12-25): ELF32 and big-endian module sections checked with clang-built objects; no code change.
- Third round (2026-12-19): arm64 and v7.3 shapes checked with clang-built objects (207 exports); fixes from a fresh review and a
  release audit: `this_module_name` read a too short field, the command panicked on a closed pipe and trusted the file size,
  `--version` and `--help`, `#[non_exhaustive]` on `Compression`, `Verdict` and `Violation`, MSRV clippy clean, CI pinned.
- Real modules, second round (2026-12-19): export values, the command line, `sign-file`-signed modules and compressed variants
  checked on the same 924 modules; fix: a file that is only the signature marker is unsigned, not truncated.
- Real modules (2026-12-16): checked against 924 modules of one 6.6.87.2 x86-64 kernel and its depmod files, with kmod 34.4 and
  binutils as ground truth; no differences. `Module::this_module_name`. The checks are ignored tests plus `tools/real_truth_*.py`.
- `kmodkit` command (`info`, `explain`), hand-rolled arguments, read-only, 256 MiB file cap.
- crates.io preparation: `repository`, keywords, categories, an `include` allow-list, `release.yml`, `docs/publishing.md`.
