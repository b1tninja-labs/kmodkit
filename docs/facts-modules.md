# Module facts

Layout facts for the `.ko` side. Every fact names its source in `docs/sources.md` (path @ tag). Where `vmlinuxkit` or
`elfreader` already owns a fact it is referenced, not restated. "Reference tag" is v6.12 unless a tag is given.

## 1. The file

A loadable module is an ELF **relocatable** file (`ET_REL`) of the target's class and byte order. The loader accepts only
one `.modinfo` section and one `.gnu.linkonce.this_module` section (`kernel/module/main.c` v6.12, `elf_validity_cache_sections`:
"Only one .modinfo section must exist", and the same for the module section). A `.ko` may have a signature trailer appended
after the ELF bytes (§6) and may be compressed as a whole (§8); signing happens before compression
(`scripts/Makefile.modinst`).

ELF header, section header table, name table and the escapes: `elfreader` owns them (the `elfreader` repository's `docs/sources.md`, facts
E1 to E17). This crate reads the minimum it needs, with the same bounds discipline (decision D1 in `ROADMAP.md`).

## 2. `.modinfo`

Section named `.modinfo`, type progbits, bytes of NUL-terminated `tag=value` strings, alignment 1. Each `MODULE_INFO(tag, v)`
emits `"tag=v"` (`__MODULE_INFO`, `include/linux/moduleparam.h`); for a built-in object the string gets a `KBUILD_MODNAME "."`
prefix, so the same macros in vmlinux's `modules.builtin.modinfo` read `name.tag=value`. Strings are separated by one or more
NULs (the reader skips any zero padding: `module_next_tag_pair`, `kernel/module/main.c`; modpost's `next_string` is the same).
A tag matches when the string starts with `tag` and the next byte is `=` (`get_next_modinfo`). Keys repeat (`alias`, `parm`,
`parmtype`, `import_ns`, `firmware`, `softdep`, `weakdep`).

Tags read from the tree:

| Tag | Emitted by | Meaning as read |
|---|---|---|
| `name` | `MODULE_INFO(name, KBUILD_MODNAME)` in the generated `.mod.c` (`add_header`) | the module name; the loader uses it if present (`info->name = get_modinfo(info, "name")`) |
| `license` | `MODULE_LICENSE` | read by `module_license_taint_check`; absent means "unspecified" and taints |
| `vermagic` | `VERMAGIC_STRING` | compared to the running kernel's, see §4 |
| `depends` | `add_depends` | comma-separated module names, empty string when none; names are the module's base name without directory (`strrchr('/')`) |
| `alias` | `MODULE_ALIAS`, device tables | repeated; `modules.alias` is built from them |
| `srcversion` | `add_srcversion`, only when non-empty | checksum of the source |
| `intree` | `MODULE_INFO(intree, "Y")` when not an external module | absent means out-of-tree: the loader taints (`get_modinfo(info, "intree")`) |
| `staging`, `test` | `drivers/staging` and `tools/testing` paths | taint markers |
| `retpoline` | compiler flags | checked by `retpoline_module_ok` |
| `livepatch` | | checked by `check_modinfo_livepatch` |
| `import_ns` | `MODULE_IMPORT_NS(ns)` -> `MODULE_INFO(import_ns, "ns")` | repeated; the namespaces this module needs (`verify_namespace_is_imported`) |
| `author`, `description`, `version`, `firmware`, `softdep`, `weakdep`, `file`, `parm`, `parmtype` | the macros | informational |
| `scmversion`, `sig_id`, `signer`, `sig_key`, `sig_hashalgo`, `signature` | not read in the loader files above | **not claimed**; kmod's `modinfo` shows signature fields from the trailer (§6) |

## 3. `.gnu.linkonce.this_module` (`struct module`)

Section name from `add_header` in modpost: `__visible struct module __this_module __section(".gnu.linkonce.this_module")`
with `.name`, optional `.init` / `.exit` set. The head of `struct module` is `enum module_state state;`, `struct list_head list;`,
`char name[MODULE_NAME_LEN];` (`include/linux/module.h` v6.12). The `.name` field is the `MODULE_NAME_LEN` =
`64 - sizeof(unsigned long)` bytes after `state` and `list`; with the natural layout the offsets are `state` 0, `list`
at one word, `name` at three words. That layout arithmetic is **derived**, not read from a compiled object; row
`this-module.name` stays `[open]` until a real `.ko` confirms it (input R2). Everything after `name` depends on the kernel
`.config` and is not parsed.

## 4. `__versions` (modversions) and `vermagic`

`struct modversion_info { unsigned long crc; char name[MODULE_NAME_LEN]; }` (`include/linux/module.h`, identical in v4.19,
v5.4, v6.4, v6.5, v6.12, v7.3). `MODULE_NAME_LEN` is `MAX_PARAM_PREFIX_LEN` = `64 - sizeof(unsigned long)`
(`include/linux/moduleparam.h`). So **the entry is always 64 bytes**; the `crc` word is 8 bytes on LP64 (the value is a
32-bit CRC zero-extended in a `unsigned long`) and the name field is **56 bytes**, on 32-bit targets 4 and **60**. The task
text's "64-byte name field" is the entry size, not the name field size. The names are NUL-terminated; modpost refuses a symbol whose
name is `>= MODULE_NAME_LEN` (v6.12: `error("too long symbol")`; v7.3: skipped from `__versions` when extended versions are on).

Section `__versions`, written by modpost `add_versions` for every unresolved symbol that belongs to another module and has a
valid CRC, in the order of `mod->unresolved_symbols`. The entry for `module_layout` is added for modversions builds
(`sym_add_unresolved("module_layout", ...)`). The entry count is `sh_size / sizeof(struct modversion_info)`
(`check_version`); a section size that is not a multiple is truncated by that division in the kernel.

**Extended modversions** (v6.14 on, modpost options `-x`): two sections, `__version_ext_crcs` (an array of `u32`) and
`__version_ext_names` (the names as consecutive NUL-terminated strings, in the same order). The loader requires both or
neither, and exactly as many names as CRCs (`elf_validity_cache_index_versions`, v7.3); a symbol whose name is too long for
`__versions` appears only in the extended pair. `check_version` v7.3 uses the extended pair when present
(`if (info->index.vers_ext_crc)`) and falls through to `__versions` otherwise.

`check_version` outcomes (v6.12 `kernel/module/version.c`), which `crc.explain` reproduces:

1. exporter supplied no CRC (`crc == NULL`): accepted;
2. importer has no `__versions` section: accepted only if forced (`try_to_force_load`);
3. a name match with equal CRC: accepted;
4. a name match with a different CRC: **"%s: disagrees about version of symbol %s"**, rejected;
5. no entry with that name: "no symbol version for %s" warned once, accepted.

`vermagic` (`check_modinfo`): `same_magic(modmagic, vermagic, has_crcs)`; when the module has a `__versions` section the
first space-delimited word (the kernel release) of both strings is skipped before `strcmp`, otherwise the whole strings must be
equal. Mismatch: "version magic '%s' should be '%s'".

## 5. Exported symbols in a `.ko`

The entry layouts of `struct kernel_symbol` and the CRC storage history are `vmlinuxkit`'s
(the `vmlinuxkit` repository's `docs/facts-kallsyms.md` §2.2 to §2.5). This section states what differs in a relocatable object.

**Sections.** Each export is emitted into its own input sections (`___ksymtab+NAME`, `___kcrctab+NAME`, with `_gpl` before
the `+` until v7.1). The `.ko` link (`ld -r`, `scripts/Makefile.modfinal`) merges them, sorted by name, into `__ksymtab`,
`__ksymtab_gpl`, `__kcrctab`, `__kcrctab_gpl` (`scripts/module-common.lds` v4.19 and v5.4, `scripts/module.lds.S` v6.4 to
v6.12) or `__ksymtab`, `__kcrctab`, `__kflagstab` (v7.3). `__ksymtab_strings` has no rule there and keeps its name. The
v4.19 and v5.4 scripts also collect `__ksymtab_unused`, `_unused_gpl` and `_gpl_future`; this crate refuses a module with
bytes in one of those (`Unsupported`) rather than leave exports out.

**Pointer fields.** The fields of an entry are not values in the file: each is carried by an entry of the relocation
section of the table (`SHT_RELA`, gABI §4.reloc), whose target is a symbol plus an addend. The forms are:

- PREL32: `.long sym - .` per field (`export.h` v4.19, v5.4, v6.4; `export-internal.h` v6.5 on), a 32-bit `S + A - P`
  relocation. The loader adds the field's address back (`offset_to_ptr`), so the field designates `S + A`.
- Absolute: a pointer per field (a `struct kernel_symbol` initialiser in `export.h`; `.quad sym` in `export-internal.h`
  from v6.5 on 64-bit), a 64-bit `S + A` relocation. x86-64 and arm64 select PREL32 from v4.19, so this form is older
  kernels and ports that do not select it (`vmlinuxkit` §2.2).

`S` for a symbol defined in a relocatable file is `st_value` bytes into the section `st_shndx` (gABI §4.symtab, Symbol
Values). So a value is known as a section and an offset, not an address. A name or namespace field must land in
`__ksymtab_strings`; a namespace is the empty string (v6.5 on) or, before that for a symbol without one, the literal 0 with
no relocation (`export.h` v5.4).

**Relocation numbers** (the only ones applied; anything else in a table is `Unsupported`):

| Machine (`e_machine`) | NONE | 64-bit `S+A` | 32-bit `S+A` | 32-bit `S+A-P` |
|---|---|---|---|---|
| x86-64 (`EM_X86_64` = 62) | `R_X86_64_NONE` 0 | `R_X86_64_64` 1 | `R_X86_64_32` 10 | `R_X86_64_PC32` 2 |
| AArch64 (`EM_AARCH64` = 183) | `R_AARCH64_NONE` 0, and 256 (withdrawn) | `R_AARCH64_ABS64` 257 | `R_AARCH64_ABS32` 258 | `R_AARCH64_PREL32` 261 |

x86-64 objects are `ELFCLASS64` and little-endian, AArch64 objects `ELFCLASS64` of either byte order (the psABI sections are
in `docs/sources.md`).

**CRC.** `__kcrctab` holds one 4-byte word per entry of its table, in the same order. From v5.19 the word is the CRC
(`SYMBOL_CRC`). Before that it is `.long __crc_<sym>` with `__crc_<sym>` declared weak (`export.h`), and genksyms defines the
symbol in a linker script (`__crc_<sym> = 0x...;`, `scripts/genksyms/genksyms.c`) applied by `ld -r`
(`scripts/Makefile.build` v4.19, v5.4): in the `.ko` it is an absolute symbol and the word a 32-bit `S + A` relocation
against it. When genksyms produced none, the weak reference stays undefined; this crate reports no CRC.
`CONFIG_MODULE_REL_CRCS` (PowerPC) is not x86-64 or arm64.

**GPL.** Before v7.1 it is the table the entry is in. From v7.1 there is one table and `__kflagstab` holds one byte per
entry, `KSYM_FLAG_GPL_ONLY` = `1 << 0`; the loader ignores `__ksymtab_gpl` and `__kcrctab_gpl` with a warning
(`find_module_sections` v7.3), and so does this crate (`Exports::ignored_gpl_tables`).

**The entry shape is inferred.** Nothing in the file states whether an entry has two or three fields. This crate takes the
one shape in which every value field is relocated to something other than a string and every name field to a string (and a
third field to a string, or is an unrelocated 0). Both fitting or neither is an error. The names are capped at 4096 bytes,
the crate's own limit.

## 6. Module signature trailer

Appended to the (uncompressed) `.ko`, in this order (`module_signature.h`, `module-signing.rst`): signature data (`sig_len`
bytes), the 12-byte information block, then the 28-byte marker `"~Module signature appended~\n"`.

```
struct module_signature { u8 algo; u8 hash; u8 id_type; u8 signer_len; u8 key_id_len; u8 __pad[3]; __be32 sig_len; }
```

Size 12 (5 + 3 + 4). `sig_len` is **big-endian** whatever the ELF's byte order. `id_type`: `PKEY_ID_PGP` 0, `PKEY_ID_X509` 1,
`PKEY_ID_PKCS7` 2 (enum order, v6.12); v7.1 renames them to `MODULE_SIGNATURE_TYPE_PKCS7 = 2` in the UAPI header and drops the
other two. Sanity (`mod_check_sig`): `sig_len >= file_len - 12` is rejected (`-EBADMSG`), a non-PKCS#7 `id_type` is rejected
(`-ENOPKG`), and `algo`, `hash`, `signer_len`, `key_id_len` and the pad bytes must be 0. Loader order (`module_sig_check`): if the
file ends with the marker, shorten by the marker, then (`mod_verify_sig`) shorten by `sig_len + 12`; the signed bytes are
everything before the signature data. The kernel does not subtract `signer_len` or `key_id_len` (they must be 0). When the loader flags ask to ignore modversions or vermagic the marker is not even looked for, so such a module is
treated as unsigned (`mangled_module` in `module_sig_check`). Verification of the PKCS#7 blob is
`sbkit`'s and the kernel's business, not this crate's.

## 7. `Module.symvers`

One line per exported symbol, written by `write_dump` (identical at v5.4? **not checked**; identical v6.5, v6.12, v7.3):

```
0x%08x \t symbol \t module \t EXPORT_SYMBOL[_GPL] \t namespace \n
```

CRC as `0x` plus 8 hex digits, tab separated, `module` is `vmlinux` for the built-in kernel (name of the object), the last field is
empty for no namespace (the line still ends `\t\n`). `read_dump` parses with `strtoul(.., 16)`, requires non-empty symbol and
module, and accepts only `EXPORT_SYMBOL` and `EXPORT_SYMBOL_GPL` in the third field. Per v6.12 `read_dump`, a different export
kind field is an error "unknown license". A symbol listed twice is not deduplicated by the writer.

## 8. Compressed modules

`scripts/Makefile.modinst` compresses a signed `.ko` with gzip (`.ko.gz`), xz (`.ko.xz`) or zstd (`.ko.zst`) (`suffix-`
variables; options per tool). kmod recognises them by leading bytes (`libkmod-file.c` v34.4): zstd `28 B5 2F FD`, xz `FD 37 7A 58 5A 00`
(`0xfd '7' 'z' 'X' 'Z' 0`), gzip (its "zlib" entry) `1F 8B`. The gzip magic is also in RFC 1952 §2.3.1 (checked by `vmlinuxkit`'s
`payload.gzip-header` row). This crate never decompresses: the caller supplies a `Decompressor`.

## 9. depmod text files

From `tools/depmod.c` v34.4:

- `modules.dep`: one line per module, `<path>:` then, for each dependency, a space and its path; the dependency list is the sorted
  transitive set (`mod_get_all_sorted_dependencies`); a module without dependencies is `<path>:`.
  Paths carry the compression suffix as installed (`mod_get_compressed_path`). The man page says the text file is only for humans.
- `modules.alias`: first line a comment `# Aliases extracted from modules themselves.`, then `alias <pattern> <modname>`.
- `modules.symbols`: comment `# Aliases for symbols, used by symbol_request().`, then `alias symbol:<name> <modname>`.
- `modules.weakdep`: comment, then `weakdep <modname> <value>`.
- the `.bin` files are a trie, described in §12.

`modules.softdep` is read too: see §13.

## 10. Why a loader says "disagrees about version of symbol"

Module `M` imports `S` and carries `S: crc_m` in `__versions`. The running kernel exports `S` with `crc_k` in its `__kcrctab`
(or `Module.symvers` of its build). Unequal CRCs are rule 4 of §4. Causes the data can show: different kernel
build or configuration (the CRC covers the symbol's type, so a changed struct changes it), a module built against another
tree, a symbol that exists in the kernel under another CRC. What the data cannot show: why the build differed.

## 11. Built-in modules: `modules.builtin.modinfo` and `modules.builtin`

`modules.builtin.modinfo` is the raw `.modinfo` section of `vmlinux.o`, copied out with `objcopy -j .modinfo -O binary`
(`scripts/Makefile.vmlinux_o` v6.12). So it is NUL-separated strings as in §2, each carrying the `KBUILD_MODNAME.` prefix:
`module.tag=value`. The module name ends at the first `.`; the tag ends at the first `=` after it, so a value may hold
either byte. kmod's reader (`libkmod-builtin.c` v34.4) refuses the file at a string with no `.`. This crate counts such a
string and goes on, as it does for one with no `=`, and skips runs of NULs as §2 does.

`modules.builtin` is made from that file (same Makefile): the values of the `file=` strings, split at spaces (modules that
share an object), adjacent repeats dropped, each written as `kernel/<value>.ko`, one per line. `depmod` refuses a line that
does not start with a letter, and names the module after the file: the part of the base name before its first `.`, with `-`
turned into `_` (`path_to_modname`, `shared/util.c` v34.4).

A module with strings in `modules.builtin.modinfo` has code in `vmlinux`, whether or not `modules.builtin` lists it (that
list comes from `file=` strings only). Its `alias=` strings are the patterns `modules.builtin.alias.bin` is made of (§12),
and its `firmware=` strings are the firmware it names (§2).

**Device-table aliases of built-ins are not in every kernel's file.** Observed, not sourced: a Fedora 6.19.10 x86-64 file
(read on 2027-01-01) has 2367 `alias=` strings, 1448 of them `pci:`; the 6.6.87.2 WSL2 file of `docs/real-index.md` has
281 `alias=` strings among 2311 strings. Which version began writing `MODULE_DEVICE_TABLE` aliases for built-ins is
**unconfirmed**: no `modpost.c` that does it was read. Where a file lacks them, a device string that only such a driver
serves matches nothing.

## 12. The `.bin` indexes

One format for `modules.dep.bin`, `modules.alias.bin`, `modules.symbols.bin`, `modules.builtin.bin` and
`modules.builtin.alias.bin` (kmod v34.4: reader `libkmod/libkmod-index.c`, writer `tools/depmod.c`). kmod does not promise
that it stays the same. All integers are 32-bit big-endian; strings end at a NUL.

**Header**, 12 bytes: magic `0xB007F457`; version, major in the high half (only `2` is read) and minor in the low half
(`depmod` writes `1`); the node word of the root. `depmod` puts the root at offset 12.

**Node word**: the low 28 bits are the node's offset from the start of the file; a zero offset means no node. Three high
bits say which parts the node has: `0x80000000` prefix, `0x40000000` values, `0x20000000` children. `depmod` never sets the
fourth, and kmod ignores it.

**Node**, the parts present, in this order:

1. prefix: a non-empty string (left out, with its flag, when empty);
2. children: `first` and `last`, one byte each, `first <= last < 128`, then `last - first + 1` node words, one for each byte
   from `first` to `last`;
3. values: a count, then that many pairs of a priority and a string.

A root with no flags has no bytes at all: that is an index with no keys, 12 bytes long.

**Keys.** The trie is path-compressed. A node's key is its parent's key, then the byte of the child slot it hangs from, then
its own prefix; the root's key is its prefix. Keys and values are 7-bit ASCII (`depmod` refuses anything else). Because a
NUL ends a key, no writer fills the slot for byte 0.

**Values** are kept in ascending priority, the module's index in `depmod`'s load order (0 for the two builtin indexes).

**What each file holds** (`output_*_bin`):

| File | Key | Value | Looked up by |
|---|---|---|---|
| `modules.dep.bin` | module name | the module's `modules.dep` line (§9) | exact key |
| `modules.alias.bin` | alias pattern, normalised | module name | wildcard |
| `modules.symbols.bin` | `symbol:<name>` | module name | wildcard |
| `modules.builtin.bin` | module name | empty string | exact key |
| `modules.builtin.alias.bin` | `alias=` values of `modules.builtin.modinfo`, normalised | module name | wildcard |

**Exact lookup** (`index_search`): match each node's prefix against the key, and follow the child of the next byte until the
key is used up; the node reached gives its values, and `modprobe` takes the first.

**Wildcard lookup** (`index_searchwild`): the stored keys are patterns and the key asked for is literal. Walk the trie along
the key. At the first `*`, `?` or `[` of a stored key, whether inside a prefix or as a child byte, stop comparing bytes:
take every stored key at and below that point and match its remainder, from that character on, against the rest of the key
with `fnmatch(pattern, rest, 0)`. The values of all matching keys, exact ones included, are returned in ascending priority.
Bytes ahead of the first wildcard are compared as they are, so a backslash there is not an escape. kmod's order among equal
priorities follows from how it builds its list and is not reproduced here.

**`fnmatch` with no flags** (POSIX.1-2024 XCU §2.14.1, §2.14.2; XBD §9.3.5): `*` matches any string, `?` any one byte, a
backslash makes the next byte literal (also inside brackets), `[...]` is a set with ranges, negated by `!`, with `]` literal
when first; a `[` with no closing `]` is literal. `/` and `.` are not special (the rules of §2.14.3 are for file names).
POSIX leaves a leading `^` and a trailing backslash unspecified: here `^` negates and a trailing backslash matches nothing.
Character classes, collating symbols and equivalence classes are not implemented; `depmod`'s normalisation, below, rejects
their nested brackets, so it cannot write them.

**Alias normalisation** (`alias_normalize`, `shared/util.c`): `depmod` stores, and `modprobe` asks for, an alias with each
`-` outside `[...]` turned into `_`; a `]` with no `[` before it, or a `[` never closed, is an error. `modules.symbols.bin`
keys are written without this step.

## 13. `modules.softdep`, and what `plan` assumes

**No description of the file was read.** The Linux man-pages corpus of `primarysource` has no `modprobe.d(5)` and no kmod
page, and `depmod.c`'s writer of this file was not read. What is used:

- The `modprobe.d` form `softdep <module> pre: <names> post: <names>`, as the kernel documentation shows it
  (`docs/sources.md`, "Soft dependencies").
- Observation of real files: the `modules.softdep` files of 22 Alpine module folders on the development machine (kernels
  4.4 to 7.3, several architectures), read on 2027-01-01. Each has a `#` comment line, then lines
  `softdep <module> <words>`. In the 12 folders whose modules are uncompressed, the lines are exactly the modules'
  `softdep=` modinfo values, one line each, under the module's name (17 532 modules read).
  The words are `pre: names`, `post: names`, or **bare names with neither** (`softdep cifs gcm`, seen beside
  `softdep cifs pre: aes`). A name can be an alias rather than a module (`pre: crc32c`).

What `plan` does with it, each **unconfirmed** as `modprobe`'s behaviour:

- Only the **first** `softdep` line that names a module counts: `kmod_module_get_softdeps` in kmod v34.4
  `libkmod/libkmod-module.c` stops at the first match ("as modprobe from module-init-tools does"), and on a real 6.6 tree
  `modprobe --show-depends` agrees (2027-01-01). kmod matches the line's name as a glob; `plan` compares names, which is
  the same for the module names `depmod` writes. This point is confirmed; the ones below are not.
- Only `pre:` and `post:` names are soft dependencies; bare words are kept by `parse_softdep` and ignored by `plan`.
- A name is a module of `modules.dep` (`-` and `_` alike), else a built-in, else every module whose `modules.alias`
  pattern matches it, else reported as missing.
- `pre:` loads before and `post:` after, unless that contradicts `modules.dep` or an earlier soft ordering.

A built-in is a name of `modules.builtin` or a module with strings in `modules.builtin.modinfo` (§11). A device string is
matched against `modules.alias` and against the `alias=` strings of the latter, and every match counts on both sides: a
built-in match is reported and nothing is loaded for it. Whether `modprobe` would stop at a `modules.alias` match is
**unconfirmed**. Firmware is listed for the built-ins reported; one that a built-in uses only through another built-in
is not found, because no file read here records dependencies between built-ins.

`modules.alias` patterns are matched as §12 reads `fnmatch`, with pattern and string normalised as there (that
`modprobe` treats the text file as it treats `modules.alias.bin` is **unconfirmed**). `modules.weakdep` is not read.
