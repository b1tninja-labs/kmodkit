# kmodkit

Read-only, sans-I/O reader for Linux loadable kernel modules (`.ko`): the ELF module file, `.modinfo`, the modversions CRC
tables, the signature trailer, compressed-module identification, `Module.symvers`, the `depmod` text and binary index files,
what a kernel build records about built-in modules, and the comparison
that explains a loader's "disagrees about version of symbol". No dependencies, no `unsafe`, no I/O.

Status: first slice (M0 to M2). Not published; `publish = false`.

## Use

```rust
use kmodkit::{Module, Symvers, crc};

let ko = std::fs::read("foo.ko")?;                 // the caller reads the file
let m = Module::parse(&ko)?;
println!("{:?}", m.modinfo.as_ref().and_then(|i| i.license()));
let symvers_text = std::fs::read_to_string("Module.symvers")?;
let kernel = Symvers::parse(&symvers_text)?;
if let Some(v) = &m.versions {
    for f in crc::explain(&v.entries, &kernel).mismatches() {
        println!("disagrees about version of symbol {}", String::from_utf8_lossy(f.name));
    }
}
# Ok::<(), Box<dyn std::error::Error>>(())
```

A compressed module goes through `compress::plain_module` with a `Decompressor` you supply. Exported symbols of a `.ko` are not
read yet: they are relocations in an `ET_REL` file (`ROADMAP.md`, rows `exports.*`).

Looking an alias up in `modules.alias.bin`, as `modprobe` would, and reading a built-in driver's `modinfo`:

```rust
use kmodkit::BuiltinModinfo;
use kmodkit::index_bin::{Index, normalize_alias};

let bytes = std::fs::read("modules.alias.bin")?;
let key = normalize_alias("pci:v00008086d000015B8sv00000000sd00000000bc02sc00i00")?;
for v in Index::parse(&bytes)?.search(key.as_bytes())? {
    println!("{}", String::from_utf8_lossy(v.value));
}
let builtin = std::fs::read("modules.builtin.modinfo")?;
if let Some(info) = BuiltinModinfo::parse(&builtin)?.module("ext4") {
    println!("{:?}", info.license());
}
# Ok::<(), Box<dyn std::error::Error>>(())
```

`Index::get` is the exact lookup, for `modules.dep.bin` and `modules.builtin.bin`. The binary format is one kmod may change.

## Command

    cargo install kmodkit
    kmodkit info foo.ko
    kmodkit explain foo.ko Module.symvers   # exit 1 on a version mismatch

Read-only; uncompressed modules only (this crate ships no decompressor).

## Read

`PLAN.md` scope and boundaries, `ROADMAP.md` the obligation matrix, `docs/sources.md` the kernel tags and version boundaries,
`docs/facts-modules.md` the layouts. Kernel and kmod sources were read to understand, never copied.

## Develop

    cargo fmt --check
    cargo clippy --all-targets -- -D warnings
    cargo test
    cargo doc --no-deps

Minimum supported Rust version: 1.85 (see `docs/msrv.md`). Contributing: `CONTRIBUTING.md`.
