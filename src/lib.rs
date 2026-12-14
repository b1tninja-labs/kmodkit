//! Read-only, sans-I/O reader for Linux loadable kernel modules (`.ko`).
//!
//! The caller supplies bytes; nothing here opens a file, loads a module, verifies a signature or decompresses. The
//! readers cover the `.modinfo` strings, the import CRC tables (`__versions` and the extended pair), the signature
//! trailer, compressed-module identification, `Module.symvers`, the `depmod` text files, and the comparison that
//! explains a loader's "disagrees about version of symbol". Also the binary `depmod` indexes (exact and wildcard
//! lookup) and what a build records about built-in modules. Layouts come from the kernel sources pinned in
//! `docs/sources.md`; `docs/facts-modules.md` states each fact once.
//!
//! Exported-symbol tables inside a `.ko` need relocation semantics that are not read yet (`ROADMAP.md`, rows `exports.*`).

pub mod builtin;
mod bytes;
pub mod compress;
pub mod crc;
pub mod elf;
mod error;
pub mod index;
pub mod index_bin;
pub mod modinfo;
pub mod module;
pub mod sig;
pub mod symvers;
pub mod versions;

pub use builtin::BuiltinModinfo;
pub use bytes::Endian;
pub use compress::{Compression, Decompressor};
pub use elf::{Class, Elf};
pub use error::{Error, Result};
pub use modinfo::ModInfo;
pub use module::{Module, Warning};
pub use symvers::Symvers;
pub use versions::{ExtVersion, VersionEntry, Versions};

/// The name of this crate, as Cargo knows it.
#[must_use]
pub const fn name() -> &'static str {
    env!("CARGO_PKG_NAME")
}
