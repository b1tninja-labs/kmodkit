# ELF32, big endian and `struct module` from a real toolchain

Measured 2026-12-25. No 32-bit, big-endian or arm64 kernel module was available, so this builds objects with a real
toolchain from the forms `modpost` writes, and reads them with `Module::parse`, `this_module_name`, the version tables, the
signature trailer and `exports`. It is a toolchain stand-in, not a kernel build: see "What this does not prove".

## Tools

Arch Linux WSL2 (x86-64 host): `clang` 23.1.5 and `ld.lld` 23.1.5; `llvm-readelf` 23.1.5 (the ground truth); gcc and OpenSSL
4.1.1 for `sign-file`; Python 3 standard library.

Kernel inputs (GPL, build inputs only, fetched by `tools/real_elf32_build.py` from `raw.githubusercontent.com/torvalds/linux`
into a directory outside the repository, never copied into it): at tags `v6.12`, `v6.14` and `v7.3`,
`include/linux/module.h`, `moduleparam.h`, `types.h`, `export.h`, `export-internal.h`, `scripts/module.lds.S`,
`include/asm-generic/codetag.lds.h`; `scripts/mod/modpost.c` was read for what it prints (`add_header`, `add_versions`,
`add_extended_versions`); `scripts/sign-file.c` and `ssl-common.h` of v6.12.

## What was built

`tools/real_elf32_build.py OUT_DIR` (refuses an `OUT_DIR` inside the repository) builds 72 objects for nine targets:

| ELF32 LE | ELF32 BE | ELF64 LE | ELF64 BE |
|---|---|---|---|
| `i386`, `arm` | `armeb`, `powerpc`, `mips` | `x86-64`, `aarch64` | `aarch64_be`, `powerpc64` |

Forms: at v6.12 `__versions` only, with a module name of the longest length (59 characters on ELF32, 55 on ELF64) and with a
short one; at v6.14 and v7.3 `__versions` with the extended pair, and the extended pair alone; at v6.12 and v7.3 three
exports made with the real `EXPORT_SYMBOL*` macros. Every object is `kmk.o` (with `init_module` and `cleanup_module`),
`kmk.mod.o` (`MODULE_INFO` strings, `__this_module` with `.name = KBUILD_MODNAME`, the version tables) and `common.o`
(`vermagic`, `retpoline`), linked `ld.lld -r -T module.lds`, then also signed with the unmodified `sign-file` and a
throwaway RSA key.

**From the kernel** (cut out of the headers by the script): `enum module_state`, `struct list_head`, the head of
`struct module` up to `char name[MODULE_NAME_LEN]`, `MODULE_NAME_LEN` and what it expands to, `struct modversion_info`,
the `MODULE_INFO` macros. **Stubbed:** the tail of `struct module` (`init`, `exit`, a one-`int` `arch` and 64 bytes of
padding; the real tail depends on the config), `asm/module.lds.h` (empty for every target, so no architecture-specific
linker rules), `compiler.h`, `linkage.h`, `stringify.h`, the `vermagic` text.

## Ground truth

`llvm-readelf` (header, sections, symbols, hex dumps) decoded by the script; the name offset is that of the first non-zero
byte of `.gnu.linkonce.this_module`; the signature truth is the size of the unsigned file and of the `.p7s` `sign-file`
saved. The script compares all of it with what it meant to emit and writes nothing that differs. kmodkit is not involved.
`tests/real_elf32.rs` (`#[ignore]`d; `KMODKIT_REAL_TRUTH=<OUT_DIR>`) then compares kmodkit's reading of the unsigned and
the signed file.

## What matched

| | |
|---|---|
| objects | 72, each also signed (144 files), 0 differences |
| `.modinfo` | 504 entries (seven per object), keys, values and order; no warnings |
| `__versions` | 378 entries: `crc` word of 4 bytes (ELF32) or 8 (ELF64) in the file's byte order, name; `0`, `0x80000000`, `0xffffffff`, the longest name |
| extended pair | 288 entries, both byte orders, including a name too long for `__versions`; alone and with `__versions`; `imports()` follows it |
| `this_module_name` | offset **12** on every ELF32 target, **24** on every ELF64 one, `aarch64` and `aarch64_be` included; a name that fills the field |
| signature trailer | `signed_len`, data length and no violation; `image` is the unsigned file; the rest reads the same |
| `exports`, nothing exported | `Ok`, no entries, no layout, on all nine targets |
| `exports`, three symbols exported | `Unsupported` on the five ELF32 targets and `powerpc64`; three entries on x86-64 and both arm64 byte orders |

The test can fail: with the name offset moved by one byte, the ELF32 `crc` word read as little endian, or the extended
`crc` read as little endian in a scratch copy of the source, it reports differences.

No kmodkit bug was found; no source change was needed.

Seen along the way: `ld.lld` keeps `SHT_REL` tables for i386, arm and mips (the addend is in the section), where the other
targets use `SHT_RELA`; kmodkit refuses these machines before it looks at the relocations.

## What this does not prove

- These are clang and `ld.lld` objects from our own stubbed sources, not a distribution's kernel build. A gcc and GNU ld
  build may differ in section order, padding and extra sections, and the arch `module.lds.h` rules were left out.
- `modpost` was not run: the `.mod.c` is a copy of what its source prints, not its output; the CRCs are our own.
- The name offset follows from the three head members only. An architecture or config that aligns them otherwise (none of
  these nine does) would not show here; m68k and other 2-byte-aligned ABIs were not built.
- No module was loaded. ELF32 and `powerpc64` export tables are refused, not read, so nothing about their layout is shown.
- The signature was not verified, and the signer is `sign-file` with a throwaway key.
- Tags `v6.12`, `v6.14` and `v7.3` only.

## How to repeat

    python3 tools/real_elf32_build.py <dir outside the repository>      # in WSL
    KMODKIT_REAL_TRUTH=<that dir> cargo test --test real_elf32 -- --ignored --nocapture
