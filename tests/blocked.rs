//! Stubs for rows that are not built. Each is `#[ignore]` with the row id in its reason; fill them in when the row is
//! built, never delete them.

#[test]
#[ignore = "row this-module.name: [real input] the layout arithmetic is derived, not read from a compiled .ko (R2)"]
fn this_module_name() {}

#[test]
#[ignore = "row exports.names: [blocked] needs relocation semantics (x86-64, AArch64 psABI) that are not in the corpus"]
fn exports_names() {}

#[test]
#[ignore = "row exports.crc: [blocked] the CRC literal needs the export names to be useful; same blocker as exports.names"]
fn exports_crc() {}

#[test]
#[ignore = "row exports.legacy-crc: [blocked] before v6.4 the CRC is a relocation against an absolute symbol"]
fn exports_legacy_crc() {}

#[test]
#[ignore = "row exports.kflags: [blocked] v7.1 __kflagstab, same blocker as exports.names"]
fn exports_kflags() {}

#[test]
#[ignore = "row exports.real: [real input] exports of a real .ko equal the Module.symvers lines of its build (R1, R2)"]
fn exports_real() {}

#[test]
#[ignore = "row index.bin: [blocked] the .bin trie is documented only in kmod's source comments and called unstable"]
fn index_bin() {}

#[test]
#[ignore = "row modinfo.builtin: [parse] modules.builtin.modinfo with `name.tag=value` strings; not built yet"]
fn modinfo_builtin() {}

#[test]
#[ignore = "row real.modinfo: [real input] a distribution .ko read field for field against modinfo(8) (R1)"]
fn real_modinfo() {}

#[test]
#[ignore = "row real.versions: [real input] __versions of a real .ko equals what a loader checks against the matching Module.symvers (R1)"]
fn real_versions() {}

#[test]
#[ignore = "row real.sig: [real input] a real signed module's trailer reads and its signed length is what sign-file hashed (R3)"]
fn real_sig() {}

#[test]
#[ignore = "row real.compressed: [real input] real .ko.xz, .ko.zst and .ko.gz are sniffed, and decompress to the same ELF (R4)"]
fn real_compressed() {}

#[test]
#[ignore = "row real.index: [real input] a real modules.dep, modules.alias and modules.symbols parse with zero rejected lines (R5)"]
fn real_index() {}
