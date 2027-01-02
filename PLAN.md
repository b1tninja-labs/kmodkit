# kmodkit plan

Written 2026-12-05 at the owner's request, after `vmlinuxkit` and `vhdkit` set the pattern. The stack layout and the layering
rule are in the `diskkit` repository's `PLAN.md`.

## Scope

Reads Linux loadable kernel modules that a caller holds as bytes and reports their structure, read-only:

- the `.ko` file: an ELF relocatable object, its `.modinfo` strings (`license`, `vermagic`, `depends`, `alias`, `srcversion`,
  `intree`, `retpoline`, `import_ns` and the rest), `.gnu.linkonce.this_module`, and the signature trailer;
- the import CRC tables, `__versions` (64-byte entries) and the v6.14 extended pair, and the explanation of a loader's
  "disagrees about version of symbol": the module's imports against a kernel's `Module.symvers` (or, later, against the
  `__ksymtab`/`__kcrctab` that `vmlinuxkit` recovers);
- exported symbols of a module (`__ksymtab`, `__kcrctab`, `__kflagstab`), once relocations are read (M3);
- compressed modules (`.ko.gz`, `.ko.xz`, `.ko.zst`): identification, and a trait for the caller's decompressor;
- the `depmod` index files: the text forms first, the `.bin` forms later.

`docs/facts-modules.md` is the facts, `docs/sources.md` the sources and the version boundaries (the module loader moved to
`kernel/module/`, modpost took over the export tables between v5.19 and v6.5, extended modversions arrived at v6.14, the signature
header moved to UAPI and `__kflagstab` replaced the `_gpl` tables at v7.1).

## Boundaries

- ELF: a minimal section-table reader lives here (`ROADMAP.md` D1). `elfreader` stays the full reader. The decision was
  revisited for M3: this crate reads one symbol table and `SHT_RELA` for the export tables and nothing more of either.
- Kernel-side tables (`vmlinux`'s `__ksymtab`, `kallsyms`): `vmlinuxkit`. It owns the layout facts of `struct kernel_symbol`
  and the CRC storage history; this crate cross-references them (`docs/sources.md`, "Cross-references") and describes only
  what is different in a relocatable object.
- Signatures: this crate parses the trailer. Checking a PKCS#7 signature, the keyrings and Secure Boot policy are `sbkit`'s
  and the kernel's. PKCS#7 itself is `pkix`'s.
- Decompression is the caller's (`ROADMAP.md` D2).
- It never loads, inserts or executes a module, reads `/sys`, or writes a file.

## Name

`kmodkit`, free on crates.io on 2026-12-05, chosen over `kmod`-style names because the kmod project's own crate names are the
neighbourhood it would be confused with. `publish = false` was removed on 2026-12-05 for 0.1.0; publishing stays the owner's decision (`docs/publishing.md`).

## Ladder

M0 sources and facts. M1 the module file (done). M2 compressed modules, `Module.symvers`, the CRC explanation, depmod text files
(done). M3 exports of a `.ko` (done). M4 real modules (x86-64 done; no arm64 or 32-bit kernel module yet). M5 builtin modinfo,
`.bin` indexes, a command (done).
