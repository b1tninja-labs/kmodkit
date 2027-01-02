# Changelog

## 0.2.0 (not yet released)

### Breaking

- `Compression`, `crc::Verdict` and `sig::Violation` are `#[non_exhaustive]`: a `match` on them needs a `_` arm.
- Every public struct with public fields is `#[non_exhaustive]`: code outside the crate can no longer build one with a
  struct literal, and a pattern needs `..`. Use `VersionEntry::new` for your own imports to `crc::explain`, and
  `plan::Texts::default()` followed by setting its fields. `plan::Request` is `#[non_exhaustive]` too.
- `Module::parse` on a gzip, xz or zstd file returns the new `Error::Compressed` with the format, not `BadMagic`.

### Added

- Exported symbols of a `.ko`: `Module::exports` / `exports::read` (name, namespace, CRC, GPL flag, value) from x86-64 and
  arm64 modules, PREL32 and absolute entries, literal and `__crc_` CRCs, `__kflagstab`; `Error::Unsupported`.
- `index_bin` (`modules.*.bin`: exact and wildcard lookup, `normalize_alias`) and `builtin` (`BuiltinModinfo`,
  `parse_builtin`, `module_name`).
- `Module::this_module_name` and `Module::imports` (the extended version table when present).
- `plan::plan` (load order from `modules.dep`, `modules.alias`, `modules.builtin`, `modules.builtin.modinfo` and
  `modules.softdep`, of which only a module's first line counts, as in `modprobe`) and `index::parse_softdep`.
- The `kmodkit` command: `info --json`, `plan --json`, `--version`, `--help`; `info` lists exports.

### Fixed

- `explain` compares the extended version table when present; version sections need `SHF_ALLOC`.
- v4.19 and v5.4 `Module.symvers` line orders; alias patterns with spaces.
- A file that is only the signature marker is unsigned, not truncated.
- The command panicked on a closed pipe and trusted the reported file size; it now reads at most 256 MiB.
- Hostile input could cost quadratic time or large memory: name tables, repeated imports, `Elf::section_name` over every
  section, export name strings (`exports::MAX_STRING_WORK`).

### Checked

- One 6.6.87.2 x86-64 kernel's 924 modules and depmod files against kmod 34.4 and binutils (last run 2027-01-01, before
  the `plan` and `--json` output was compared with anything); signed and compressed variants made from them.
- arm64, ELF32 and big-endian only on objects built with clang and `ld.lld`, not on a kernel build.
- Reviewed, fuzzed and mutation-tested; the README examples are compiled by the tests, not run.

## 0.1.0 (2026-12-05)

Published from commit `c3ff953`.

- `Module::parse` (ET_REL ELF, signature trailer split, `.modinfo`, `__versions`, extended versions), `ModInfo`,
  `Versions` and `parse_extended`, `sig::find`, `Compression::sniff` and the `Decompressor` seam, `Symvers`,
  `crc::explain` and `crc::same_magic`, `index::{parse_dep, parse_alias, parse_symbols}`.
- `kmodkit` command (`info`, `explain`), read-only, 256 MiB file cap.
