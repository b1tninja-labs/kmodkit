# kmodkit

Read-only, sans-I/O reader for Linux loadable kernel modules (`.ko`): the ELF module file, `.modinfo`, the modversions CRC
tables, the exported symbols, the signature trailer, compressed-module identification, `Module.symvers`, the `depmod` text and
binary index files, what a kernel build records about built-in modules, and the comparison
that explains a loader's "disagrees about version of symbol". No dependencies, no `unsafe`, no I/O.

Status: 0.2.0 (0.1.0 on crates.io has no export, binary index or built-in readers). Checked on synthetic files, on objects built with clang in the forms the kernel writes (arm64, 32-bit,
big-endian), and on the 924 modules of one real 6.6 x86-64 kernel, unsigned as shipped, with compressed variants made with the
kernel's own settings and 20 of them signed with its `sign-file`. Not yet checked: a real arm64 or 32-bit kernel module, a
distribution-signed or distribution-compressed module, or a mismatch against a real `Module.symvers`.

## Use

```sh
cargo add kmodkit
```

The library never opens a file: you read the bytes and pass them in, and the results borrow from them. Names and values are
bytes (`&[u8]`) wherever the kernel does not require UTF-8.

### A module: modinfo, imports, exports

```rust,no_run
use kmodkit::Module;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let ko = std::fs::read("foo.ko")?; // uncompressed; see "Compressed modules" below
    let m = Module::parse(&ko)?;

    if let Some(info) = &m.modinfo {
        println!("license {:?}, depends {:?}", info.license(), info.depends());
    }

    // The imported symbols that carry a CRC. `None` means the module has no version table (for example a kernel
    // built without MODVERSIONS), not that it imports nothing.
    for import in m.imports().unwrap_or_default() {
        println!("{:#010x} {}", import.crc_word, String::from_utf8_lossy(import.name));
    }

    for e in &m.exports()?.entries {
        println!("{} crc={:?} gpl={}", String::from_utf8_lossy(e.name), e.crc, e.gpl_only);
    }
    Ok(())
}
```

`Module::exports` applies the relocations of the export tables. Each export has its name, namespace, CRC, GPL flag and value
(a section and offset: a `.ko` has no addresses). x86-64 and arm64 only; another machine that exports anything is
`Error::Unsupported`.

### Why a module is refused: CRC mismatches

```rust,no_run
use kmodkit::crc::{self, Verdict};
use kmodkit::{Module, Symvers};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let ko = std::fs::read("foo.ko")?;
    let symvers = std::fs::read_to_string("Module.symvers")?; // from the build of the kernel that refuses the module
    let kernel = Symvers::parse(&symvers)?;

    let Some(imports) = Module::parse(&ko)?.imports() else {
        println!("no version table, nothing to compare");
        return Ok(());
    };
    for f in crc::explain(&imports, &kernel).findings {
        let name = String::from_utf8_lossy(f.name);
        match f.verdict {
            Verdict::Mismatch { module_crc, export } => println!(
                "disagrees about version of symbol {name}: module {module_crc:#010x}, kernel {:#010x}",
                export.crc
            ),
            Verdict::NotExported => println!("{name} is not in this Module.symvers"),
            _ => {}
        }
    }
    Ok(())
}
```

Use `Module::imports`, not `Module::versions`: it prefers the extended version table (read by kernels from v6.14) when the
module has one. No mismatch does not mean the module will load: a `NotExported` symbol is normally an unknown-symbol error (unless the list is
incomplete, say it lacks another out-of-tree module's exports), and so can the version magic (`crc::same_magic`).

### Compressed modules

`Module::parse` does not decompress: given a `.ko.zst`, `.ko.xz` or `.ko.gz` it fails with `Error::Compressed`, naming the format. This crate ships
no decompressor; implement `Decompressor` with the library of your choice and pass the file through `compress::plain_module`,
which returns uncompressed input unchanged.

```rust,no_run
use kmodkit::{Compression, Decompressor, Error, Module, compress};

struct MyDecompressor;

impl Decompressor for MyDecompressor {
    fn decompress(&self, format: Compression, input: &[u8], max_output: usize) -> Result<Vec<u8>, Error> {
        // Call your gzip, xz or zstd library here, and stop once the output passes `max_output` bytes.
        let _ = (format, input, max_output);
        Err(Error::Decompress("no decompressor wired up"))
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let file = std::fs::read("foo.ko.zst")?;
    let ko = compress::plain_module(&file, &MyDecompressor, 256 << 20)?; // keep `ko` alive: `Module` borrows it
    let m = Module::parse(&ko)?;
    println!("{:?}", m.modinfo.and_then(|i| i.name()));
    Ok(())
}
```

### Aliases and built-in modules

Which modules does `modules.alias.bin` name for a device, and what does a built-in driver's `modinfo` say?

```rust,no_run
use kmodkit::BuiltinModinfo;
use kmodkit::index_bin::{Index, normalize_alias};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // `modules.alias.bin` is in `/lib/modules/<release>/`.
    let bytes = std::fs::read("modules.alias.bin")?;
    // If the alias comes from a sysfs `modalias` file, `trim_end` it first: the newline is not part of it.
    let key = normalize_alias("pci:v00008086d000015B8sv00000000sd00000000bc02sc00i00")?;
    for v in Index::parse(&bytes)?.search(key.as_bytes())? {
        println!("{}", String::from_utf8_lossy(v.value)); // a module name
    }

    let builtin = std::fs::read("modules.builtin.modinfo")?;
    if let Some(info) = BuiltinModinfo::parse(&builtin)?.module("ext4") {
        println!("{:?}", info.license());
    }
    Ok(())
}
```

| Index | Method | Key | Value |
|---|---|---|---|
| `modules.alias.bin`, `modules.builtin.alias.bin` | `search` | `normalize_alias(alias)` | module name |
| `modules.symbols.bin` | `search` | `symbol:<name>`, not normalised | module name |
| `modules.dep.bin` | `get` | module name, `_` for `-` | the module's `modules.dep` line |
| `modules.builtin.bin` | `get` | module name, `_` for `-` | empty; a non-empty result means built in |

An absent key is an empty list, not an error. These are the index lookups only: nothing here reads `modprobe.d` aliases,
blacklists or options. The binary format is one kmod may change.

## Command

```sh
cargo install kmodkit
kmodkit info foo.ko
kmodkit explain foo.ko Module.symvers
```

### JSON, for other programs

```sh
kmodkit info --json a.ko b.ko
kmodkit plan --json --dir /path/to/lib/modules/6.1.0 --module ext4 --modalias 'pci:v00008086d...'
```

UTF-8, one object to a line, each with `"format":1`. Exit 0 when every input was read, 1 when one was refused (its line is
`{"format":1,"path":...,"error":...}`), 2 for a usage error.

`info` writes a line for each uncompressed module: `path`, `class` (32 or 64), `endian` (`little` or `big`), `machine`
(the ELF number), `name` (the modinfo tag, else the name in `struct module`; or null), `vermagic` (or null), `depends`
(the names of the comma lists), `softdep`, `firmware` and `alias` (the modinfo values in file order). A value that is not
UTF-8 in one of these, or a line over 8 MiB, refuses the file.

`plan` writes one line: `modules` (objects with `name` and `path`, in load order), `builtin`, `unknown` (requests that
matched nothing, as given), `softdep_missing` and `builtin_firmware` (objects with `module` and `firmware`: what the
modules of `builtin` name as firmware, each pair once). It reads `modules.dep` (required), `modules.alias`,
`modules.builtin`, `modules.builtin.modinfo` and `modules.softdep` in the folder, each a regular file of at most 32 MiB,
and no module file. A `firmware` string is the file's, unchecked: check it before making a path of it. A line over 64 MiB
is refused. Paths in `modules.dep`
must be relative and stay inside the folder; whether a link on disk leads out is for whoever opens the module. A
`--modalias` is matched against `modules.alias` and the `alias=` strings of `modules.builtin.modinfo`; some kernels leave
the device aliases of built-in drivers out of that file, and then such a device is still `unknown`. Soft
dependencies are read as `docs/facts-modules.md` §13 says, which is observation and not a specification.

`explain` exits 1 on a CRC mismatch, 2 on a usage, read or parse error, and 0 otherwise (also when symbols are not exported or the
module has no version table). All commands are read-only; `info` and `explain` take uncompressed modules only.

## Read

`PLAN.md` scope and boundaries, `ROADMAP.md` the obligation matrix, `docs/sources.md` the kernel tags and version boundaries,
`docs/facts-modules.md` the layouts. Kernel and kmod sources were read to understand, never copied.

## Develop

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo doc --no-deps
```

Minimum supported Rust version: 1.85 (see `docs/msrv.md`). Contributing: `CONTRIBUTING.md` in the repository.
