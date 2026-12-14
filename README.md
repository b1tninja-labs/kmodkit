# kmodkit

Read-only, sans-I/O reader for Linux loadable kernel modules (`.ko`): the ELF module file, `.modinfo`, the modversions CRC
tables, the exported symbols, the signature trailer, compressed-module identification, `Module.symvers`, the `depmod` text files, and the comparison
that explains a loader's "disagrees about version of symbol". No dependencies, no `unsafe`, no I/O.

Status: M0 to M2, and the export tables of M3 (checked on synthetic modules, not yet on a real `.ko`). Not published.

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

A compressed module goes through `compress::plain_module` with a `Decompressor` you supply.

Exported symbols come from `Module::exports`, which applies the relocations of the export tables:

```rust
# use kmodkit::Module;
# let ko = std::fs::read("foo.ko")?;
for e in &Module::parse(&ko)?.exports()?.entries {
    println!("{} {:?} gpl={}", String::from_utf8_lossy(e.name), e.crc, e.gpl_only);
}
# Ok::<(), Box<dyn std::error::Error>>(())
```

Each export has its name, namespace, CRC, GPL flag and value (a section and offset: a `.ko` has no addresses). x86-64 and
arm64 only; another machine that exports anything is `Error::Unsupported`.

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
