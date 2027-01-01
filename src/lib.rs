//! Read-only, sans-I/O reader for Linux loadable kernel modules (`.ko`).
//!
//! The caller supplies bytes; nothing here opens a file, loads a module, verifies a signature or decompresses. The
//! readers cover the `.modinfo` strings, the import CRC tables (`__versions` and the extended pair), the exported
//! symbols, the signature trailer, compressed-module identification, `Module.symvers`, the `depmod` text files and binary
//! indexes (exact and wildcard lookup), what a build records about built-in modules, and the comparison that explains a
//! loader's "disagrees about version of symbol". Layouts come from the kernel sources pinned in `docs/sources.md`,
//! relocation types from the x86-64 and `AArch64` psABIs cited there; `docs/facts-modules.md` states each fact once.
//!
//! [`Module::exports`] reads the export tables of an x86-64 or `AArch64` module (name, namespace, CRC, GPL flag and
//! where the value is). It has been checked against synthetic modules and against the 924 modules of a 6.6 x86-64
//! kernel (`docs/real-exports.md`); [`Module::this_module_name`] reads the module's own name.
//!
//! # Where to start
//!
//! | Task | Entry point |
//! |---|---|
//! | Read an uncompressed `.ko`: modinfo, imports, exports | [`Module::parse`] |
//! | Read a `.ko.gz`, `.ko.xz` or `.ko.zst` | [`compress::plain_module`], then [`Module::parse`] |
//! | Explain CRC mismatches | [`Module::imports`], [`Symvers::parse`], [`crc::explain`] |
//! | Look up `modules.*.bin` | [`index_bin::Index`] |
//! | Read the `depmod` text files | [`index`] |
//! | Order what to load from a module folder | [`plan::plan`] |
//! | Built-in modules | [`BuiltinModinfo`], [`builtin`] |

pub mod builtin;
mod bytes;
pub mod compress;
pub mod crc;
pub mod elf;
mod error;
pub mod exports;
pub mod index;
pub mod index_bin;
pub mod modinfo;
pub mod module;
pub mod plan;
pub mod sig;
mod symtab;
pub mod symvers;
pub mod versions;

pub use builtin::BuiltinModinfo;
pub use bytes::Endian;
pub use compress::{Compression, Decompressor};
pub use elf::{Class, Elf};
pub use error::{Error, Result};
pub use exports::{Export, Exports};
pub use modinfo::ModInfo;
pub use module::{Module, Warning};
pub use symvers::Symvers;
pub use versions::{ExtVersion, VersionEntry, Versions};

/// The name of this crate, as Cargo knows it.
#[must_use]
pub const fn name() -> &'static str {
    env!("CARGO_PKG_NAME")
}

/// Compiles the README's examples with the doctests.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
