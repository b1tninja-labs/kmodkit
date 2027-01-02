# kmodkit sources

Retrieval date for everything below: **2026-12-05** (M0). Kernel files were fetched as raw text from
`https://raw.githubusercontent.com/torvalds/linux/<tag>/<path>` and kmod files from
`https://raw.githubusercontent.com/kmod-project/kmod/<tag>/<path>`, then read. They are **read to understand, never copied**:
the kernel and kmod are GPL or LGPL, this crate is Apache-2.0 original code. Every fact the code relies on is
written down in `docs/facts-modules.md` with its source here; nothing is from memory.

## Pinned tags

| Tag | Why pinned |
|---|---|
| v4.19 | oldest tag read: the `struct module_signature` still sits inside `kernel/module_signing.c`; first PREL32 tag |
| v5.4 | `include/linux/module_signature.h` exists (absent in v5.3); namespace field and `MODULE_IMPORT_NS` era |
| v6.4 | last tag where the compiler emits `__ksymtab` from C (`export.h`) |
| v6.5 | modpost emits `__ksymtab` and CRC literals (`export-internal.h` first read here) |
| v6.12 | the reference tag for every layout in this crate (an LTS release; the same tag `vmlinuxkit` used) |
| v7.3 | newest stable tag at retrieval (v7.4 was at rc5): extended modversions, `__kflagstab`, UAPI signature header |

Tags v6.13 to v7.2 were probed by presence of specific strings only (below), not read in full. GitHub rate-limited
(HTTP 429) some later probes: where a probe could not be completed the boundary says "unchecked".

## Kernel sources read (path @ tag)

| Path | Tags | Used for |
|---|---|---|
| `include/linux/module.h` | v4.19, v5.4, v6.4, v6.5, v6.12, v7.3 | `struct modversion_info`, `MODULE_NAME_LEN`, the `MODULE_*` macros that become `.modinfo` tags, `struct module` head (state, list, name) |
| `include/linux/moduleparam.h` | v6.12, v7.3 | `MAX_PARAM_PREFIX_LEN` (64 - sizeof(unsigned long)), `__MODULE_INFO` (the `.modinfo` string form, `KBUILD_MODNAME "."` prefix for built-in) |
| `include/linux/export.h` | v4.19, v5.4, v6.4, v6.5, v6.12, v7.3 | export macros; v6.5 on only a marker section |
| `include/linux/export-internal.h` | v6.4, v6.5, v6.12, v7.3 | `__KSYMTAB`, `SYMBOL_CRC`, section names `___ksymtab+NAME`, `___kcrctab+NAME`, v7.x `___kflagstab+NAME` |
| `include/linux/module_symbol.h` | v7.3 | `KSYM_FLAG_GPL_ONLY = 1 << 0` (only the line was read) |
| `include/linux/module_signature.h` | v5.4, v6.4, v6.5, v6.12, v7.3 | marker string, `enum pkey_id_type`, `struct module_signature` |
| `include/uapi/linux/module_signature.h` | v7.3 | `MODULE_SIGNATURE_MARKER`, `enum module_signature_type` (PKCS7 = 2 explicit), `struct module_signature` with `__u8`/`__be32` |
| `kernel/module_signature.c` | v5.4, v6.4, v6.5, v6.12, v7.3 | `mod_check_sig`: the sanity checks on the information block; compiled unmodified (v6.12, v7.3) as the ground truth of `docs/real-sig.md` |
| `kernel/module_signing.c` | v4.19, v5.4 | the pre-split home of the trailer code |
| `kernel/module/signing.c` | v6.4, v6.5, v6.12, v7.3 | `module_sig_check`, `mod_verify_sig`: trailer location and the order of the strip |
| `kernel/module/version.c` | v6.4, v6.5, v6.12, v7.3 | `check_version` ("disagrees about version of symbol"), `same_magic`, `module_layout` |
| `kernel/module/main.c` | v6.2, v6.4, v6.5, v6.12, v7.3 | `module_next_tag_pair`, `get_next_modinfo`, the ELF validity checks, which tags the loader reads, `find_module_sections`, `elf_validity_cache_index_versions` (v7.3) |
| `kernel/module.c` | v4.19, v5.4 | the pre-split loader |
| `kernel/module/internal.h` | v6.12, v7.3 | `struct kernel_symbol` (both forms), `__start___kflagstab` |
| `scripts/mod/modpost.c` | v4.19, v5.4, v6.4, v6.5, v6.12, v7.3 | `.modinfo` emission, `add_versions`, `add_extended_versions`, `add_depends`, `write_dump` (the `Module.symvers` line), `read_dump` (its parser) |
| `scripts/mod/modpost.h` | v6.12 | symbol types |
| `scripts/sign-file.c`, `scripts/ssl-common.h` | v6.12, v7.3 | read for the trailer writer; behaviour agrees with `module_signature.h`. Compiled unmodified in a scratch directory outside the repository to sign real modules (`docs/real-sig.md`); the two tags differ in the CMS flags only by `CMS_NO_SIGNING_TIME`, which has no effect without signed attributes |
| `scripts/Makefile.modinst` | v6.12, v7.3 | signing happens before compression (`.ko` signed, then gzip, xz or zstd); the three compression commands (`gzip -n -f`, `xz --check=crc32 --lzma2=dict=1MiB -f`, `zstd --rm -f -q`), identical at both tags; read 2026-12-19 |
| `Documentation/kbuild/modules.rst` | v6.12 | out-of-tree module conventions, `Module.symvers` |
| `Documentation/admin-guide/module-signing.rst` | v6.12 | the trailer, `CONFIG_MODULE_SIG*`, "~Module signature appended~" prose |
| `scripts/Makefile.vmlinux_o` | v6.12 | how `modules.builtin.modinfo` and `modules.builtin` are made (read 2026-12-13) |
| `Documentation/kbuild/kbuild.rst` | v6.12 | what those two files are for (read 2026-12-13) |

URL pattern for each: `https://raw.githubusercontent.com/torvalds/linux/<tag>/<path>`; files that did not exist at a tag
(404) are the evidence for the "first tag" boundaries below.

## kmod sources read (path @ v34.4)

| Path | Used for |
|---|---|
| `man/modules.dep.5.scd`, `man/modules.dep.bin.5` | what `modules.dep` and `modules.dep.bin` are (the man page says the text file is for humans only, the format may change) |
| `man/depmod.8.scd`, `man/modinfo.8.scd`, `man/depmod.d.5.scd` | tool behaviour |
| `tools/depmod.c` | the `.bin` writers (`index_insert`, `index_write`, `output_*_bin`, facts §12, read 2026-12-13) and the text file writers: `output_deps` (`path:` then space-separated dependency paths, transitive and sorted), `output_aliases` (`alias <pattern> <module>`), `output_symbols` (`alias symbol:<name> <module>`), `output_weakdeps` |
| `libkmod/libkmod-index.c` | the `.bin` index header, node layout, exact and wildcard lookup (facts §12); read 2026-12-13 |
| `libkmod/libkmod.c`, `libkmod/libkmod-module.c` | which lookup each index gets, and that `modprobe` normalises an alias before asking |
| `libkmod/libkmod-builtin.c` | kmod's reader of `modules.builtin.modinfo` (§11); read 2026-12-13 |
| `shared/util.c` | `alias_normalize`, `path_to_modname`, `modname_normalize`; read 2026-12-13 |
| `libkmod/libkmod-file.c` | compressed-module magics kmod recognises (zstd, xz, gzip) |
| `libkmod/libkmod-file-xz.c`, `libkmod/libkmod-file-zstd.c`, `libkmod/libkmod-file-zlib.c` | what kmod does after the magic: `lzma_stream_decoder(.., LZMA_CONCATENATED)`; `ZSTD_getFrameContentSize` of the first frame must be known and non-zero, then one `ZSTD_decompress` into a buffer of that size; `gzread` until it returns 0; read 2026-12-19 |
| `libkmod/libkmod-signature.c`, `libkmod/libkmod-elf.c`, `libkmod/libkmod-module.c` | cross-check of the trailer and of the `__versions` / `.modinfo` readers (kmod's own `modinfo` view) |

The local man-page corpus holds only the Linux man-pages project (no `kmod` pages); the primarysource MCP has no kernel or kmod
corpus (`rfc_*`, `itu_*` and the others do not cover them). So the kernel tree and kmod tags above are the primary
sources, and `docs/sources.md` is where they are pinned.

## Kernel sources read for the export rows (retrieved 2026-12-13)

Same URL pattern and the same rule: read, never copied.

| Path | Tags | Used for |
|---|---|---|
| `include/linux/export.h` | v4.19, v5.4, v6.4 | the C and `asm` forms of an entry, 2 or 3 fields, the literal 0 namespace, `__CRC_SYMBOL` |
| `include/linux/export-internal.h` | v6.4, v6.5, v6.12, v7.3 | `__KSYMTAB` (PREL32 and `.quad`), `SYMBOL_CRC`, `SYMBOL_FLAGS` |
| `scripts/module-common.lds` | v4.19, v5.4 | the `.ko` link merges `___ksymtab+*` and the rest |
| `scripts/module.lds.S` | v6.4, v6.5, v6.12, v7.3 | the same, and `__kflagstab` at v7.3 |
| `arch/arm64/include/asm/module.lds.h` | v6.12 | adds no rule for the export sections |
| `scripts/Makefile.modfinal` | v6.12 | the `.ko` is `ld -r` with `module.lds` |
| `scripts/Makefile.build` | v4.19, v5.4, v6.4 | the genksyms linker script applied by `ld -r` before v6.4 |
| `scripts/genksyms/genksyms.c` | v4.19, v5.4 | `__crc_<sym> = 0x%08lx;` |
| `include/linux/module_symbol.h` | v7.3 | `KSYM_FLAG_GPL_ONLY` |
| `kernel/module/internal.h` | v6.12, v7.3 | `struct kernel_symbol` |
| `kernel/module/main.c` | v6.12, v7.3 | `offset_to_ptr` use, namespace 0, `find_module_sections` (`__kflagstab`, obsolete `_gpl`) |
| `arch/x86/kernel/module.c`, `arch/arm64/kernel/module.c` | v6.12 | cross-check of which relocation types a module loader applies |

## ELF and psABI documents for the export rows

Read through the `primarysource` `elf_*` tools (the local ELF corpus, pinned 2026-12-05).

| Citation | Used for |
|---|---|
| System V gABI (14th draft, status draft) §4.sheader | `SHT_SYMTAB` 2, `SHT_RELA` 4, `SHT_REL` 9, `SHT_SYMTAB_SHNDX` 18, `sh_link` and `sh_info` of a relocation section, `SHN_UNDEF` 0, `SHN_LORESERVE` 0xff00, `SHN_ABS` 0xfff1, `SHN_XINDEX` 0xffff |
| gABI §4.symtab | `Elf64_Sym`, `STB_WEAK` 2, `st_value` as a section offset in a relocatable file, `SHT_SYMTAB_SHNDX` |
| gABI §4.reloc | `Elf64_Rela`, `ELF64_R_SYM`, `ELF64_R_TYPE`, `STN_UNDEF`, composed relocations (refused here) |
| System V psABI AMD64 1.0 (status draft) §4.1.1 | `ELFCLASS64`, `ELFDATA2LSB`, `EM_X86_64` = 62 |
| psABI AMD64 §4.4.1, Table 4.9 | `R_X86_64_NONE` 0 (none); `R_X86_64_64` 1 (word64, S+A); `R_X86_64_PC32` 2 (word32, S+A-P); `R_X86_64_32` 10 (word32, S+A, must zero-extend); LP64 uses `Elf64_Rela` only |
| Arm AAELF64 (2026Q3) §5.2, §5.2.1 | `EM_AARCH64` = 183, `ELFCLASS64`, either byte order |
| AAELF64 §5.7.4 | `R_AARCH64_NONE` 0; 256 withdrawn, treated as NONE |
| AAELF64 §5.7.5 | `R_AARCH64_ABS64` 257 (S+A); `R_AARCH64_ABS32` 258 (S+A); `R_AARCH64_PREL32` 261 (S+A-P) |

`elfreader` owns the ELF facts (E1 to E28). Its directory was empty on the machine where the export rows were written, so the
symbol and relocation entry layouts were read from the gABI sections above and cited to them.

## Standards

Pattern matching in the wildcard lookup: POSIX.1-2024, XCU §2.14 and XBD §9.3.5, read on 2026-12-13 through the
`primarysource` `posix_*` tools.

## Soft dependencies (2027-01-01)

Read through the `primarysource` MCP server. Searches of its `man`, `linuxsrc` and `zim` collections found no
`modprobe.d(5)` page and no `depmod` source, so the file format of `modules.softdep` has no described source here.

| Citation | Used for |
|---|---|
| `linuxdoc:networking/bonding@ffc253263a13` §2.7 ("8.2 Ethernet Device Renaming") | `softdep <module> pre: <names>` in `modprobe.d`, loaded before the module |
| `linuxdoc:driver-api/rapidio/rapidio@ffc253263a13` §1.12 | the same, with `post:` |
| Real Alpine `modules.softdep` files on the development machine (observation, not a specification) | the line shape, bare names and alias names (`docs/facts-modules.md` §13) |

## Cross-references (one owner per fact)

| Fact | Owner | Where |
|---|---|---|
| `struct kernel_symbol` layouts (absolute 2 and 3 words, PREL32 8 and 12 bytes), `__ksymtab` / `__kcrctab` section and boundary names, the CRC storage history, PREL32 architectures | `vmlinuxkit` | `../vmlinuxkit/docs/facts-kallsyms.md` §2.2 to §2.5 |
| ELF header, section header, symbol and relocation entry layouts, the escapes | `elfreader` | the `elfreader` repository's `docs/sources.md`, facts E1 to E28 (the gABI) |
| The `.ko` side: relocatable `__ksymtab`, `__versions`, `.modinfo`, the signature trailer, `Module.symvers`, the depmod text files | `kmodkit` | `docs/facts-modules.md` |
| Module signature verification, Secure Boot policy | `sbkit` | this crate parses the trailer, never verifies |

`vmlinuxkit/docs/facts-kallsyms.md` §2.3 says "`___ksymtab+NAME` / `___ksymtab_gpl+NAME`" and §2.4 that v6.5+ emits the CRC
literal; both agree with what was read here for v6.12 (`export-internal.h`). That file does not yet record the v7.1
change below (no `_gpl` tables; `__kflagstab`), which is **a fact `vmlinuxkit` owns** because it describes `vmlinux`;
the coordinator should relay it (see `docs/facts-modules.md` §7).

## Version boundaries found

Each was established by whether a file or a string exists at a tag. "First tag" means the first tag where it is
present among those probed; a neighbouring tag listed as "unchecked" was not reachable.

| Boundary | First tag | Evidence |
|---|---|---|
| `include/linux/module_signature.h` exists | v5.4 | 404 at v5.3 for the header and for `kernel/module_signature.c`; present at v5.4. Before it the struct sat in `kernel/module_signing.c` (v4.19, v5.3) |
| `kernel/module.c` split into `kernel/module/*.c` | v6.2 at the latest | `kernel/module/main.c` present at v6.2, absent v6.1 and v6.0 probes were rate-limited (unchecked) |
| modpost emits the CRC as a literal (`SYMBOL_CRC(sym, 0x..., sec)` in `___kcrctab+NAME`) | **v5.19** | `SYMBOL_CRC` is in `scripts/mod/modpost.c` at v5.19 and not at v5.18 (checked 2026-12-13). `vmlinuxkit/docs/facts-kallsyms.md` §2.4 and §2.5 say v6.5; up to v6.4 the C macros in `export.h` still emit `__ksymtab` but modpost already emits the CRC. Before it the CRC is `.long __crc_<sym>` against an absolute symbol, a relocation in a `.ko` |
| modpost also emits `KSYMTAB_FUNC/DATA` (the `__ksymtab` entries); `export.h` keeps only a marker | v6.5 | `KSYMTAB_` call in modpost.c at v6.5, not at v6.4 |
| `__versions` entry: `unsigned long crc; char name[MODULE_NAME_LEN]` | unchanged v4.19 to v7.3 | identical struct at every tag read |
| `MODULE_NAME_LEN` is `64 - sizeof(unsigned long)` | unchanged; spelled `__MODULE_NAME_LEN` from v6.17 | same value |
| extended modversions: `__version_ext_crcs` (`u32[]`) and `__version_ext_names` (NUL-separated), long names allowed | v6.14 | string absent in modpost.c at v6.13, present at v6.14 (and every tag after) |
| modpost option `-b` basic versions, `-x` extended versions | with v6.14 | `basic_modversions`, `extended_modversions` booleans in v7.3 modpost; which kernel configs enable which was not read |
| `struct module_signature` moves to UAPI `include/uapi/linux/module_signature.h`; `MODULE_SIG_STRING` becomes `MODULE_SIGNATURE_MARKER`; `PKEY_ID_PKCS7` becomes `MODULE_SIGNATURE_TYPE_PKCS7 = 2` | v7.1 | UAPI header absent at v7.0, present at v7.1; the bytes are identical, only names change |
| no `___ksymtab_gpl` / `___kcrctab_gpl` sections; a `___kflagstab+NAME` byte per symbol with `KSYM_FLAG_GPL_ONLY = 1 << 0`; the loader warns "ignoring obsolete section __ksymtab_gpl" | v7.1 | `export-internal.h`: `sec` parameter present at v7.0, gone with `SYMBOL_FLAGS` at v7.1 |
| `check_version` prefers extended info when present, `crc` pointer type `u32` | v7.3 read (first tag with extended info in the loader is not pinned) | `kernel/module/version.c` v7.3 vs v6.12 diff |
| PREL32 `kernel_symbol` and the namespace field | owned by `vmlinuxkit` (v4.19, v5.4) | the `vmlinuxkit` repository's `docs/facts-kallsyms.md` §2.5 |
| ksymtab no longer emitted by the compiler from C | v6.5 | same file |

## Not read, so not claimed

- **Relocation types other than the ones in `docs/facts-modules.md` §5**, and `SHT_REL` form relocations in an export
  table (refused as unsupported).
- **Export tables of machines other than x86-64 and AArch64** (refused as unsupported).
- **`struct module` beyond `state`, `list`, `name`.** The remainder depends on the kernel's `.config` (the head has an
  optional `build_id`). Offsets of `init` and `exit` are not derivable from the header alone.
- **`depmod.d`, `modprobe.d`, `modules.order`, `modules.devname`, `modules.weakdep`, `modules.builtin.ranges`**, and any
  description of `modules.softdep` (observed only, above).
- **MODULE_DEVICE_TABLE output** (`file2alias.c` generates `alias` strings from device ID tables). The sections are not parsed;
  the finished `alias=` strings in `.modinfo` are.
- Whether kernels before v4.19 have the same `.modinfo` and `__versions` layout: not read.
