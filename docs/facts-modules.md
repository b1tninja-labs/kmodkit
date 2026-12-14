# Module facts

Layout facts for the `.ko` side. Every fact names its source in `docs/sources.md` (path @ tag). Where `vmlinuxkit` or
`elfreader` already owns a fact it is referenced, not restated. "Reference tag" is v6.12 unless a tag is given.

## 1. The file

A loadable module is an ELF **relocatable** file (`ET_REL`) of the target's class and byte order. The loader accepts only
one `.modinfo` section and one `.gnu.linkonce.this_module` section (`kernel/module/main.c` v6.12, `elf_validity_cache_sections`:
"Only one .modinfo section must exist", and the same for the module section). A `.ko` may have a signature trailer appended
after the ELF bytes (§6) and may be compressed as a whole (§8); signing happens before compression
(`scripts/Makefile.modinst`).

ELF header, section header table, name table and the escapes: `elfreader` owns them (`../elfreader/docs/sources.md`, facts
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

Section names and entry shapes are the `vmlinuxkit` facts (`../vmlinuxkit/docs/facts-kallsyms.md` §2.2 to §2.5): `__ksymtab`,
`__ksymtab_gpl`, `__kcrctab`, `__kcrctab_gpl`, `__ksymtab_strings`, in a `.ko` as input sections `___ksymtab+NAME` merged by the
linker (`.ko` is an `ld -r` product: the loader finds `__ksymtab`, `__ksymtab_gpl`, `__kcrctab`, `__kcrctab_gpl` by name,
`find_module_sections`, v6.12).

What differs from `vmlinux` and is this crate's: in a relocatable object the PREL32 or absolute pointer fields of a
`kernel_symbol` are **zero in the file bytes and carried by relocations** in `.rela__ksymtab`; before v6.4 the CRC is a relocation
against the absolute symbol `__crc_<sym>`, from v6.4 a literal word. Recovering names and values from a `.ko` therefore
needs the processor-specific relocation semantics, which are not read (`docs/sources.md`, "Not read"). So only the *CRC literal*
case (v6.4 and later) is a pure byte read; names always need relocations or symbols. Rows `exports.*` are `[blocked]`.

v7.1 and later: no `__ksymtab_gpl` / `__kcrctab_gpl` (the loader says "ignoring obsolete section"); the GPL-only bit is a byte per
symbol in `__kflagstab` (`KSYM_FLAG_GPL_ONLY` = `1 << 0`), parallel to `__ksymtab`.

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
