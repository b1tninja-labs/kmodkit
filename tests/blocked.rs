//! Stubs for rows that are not built. Each is `#[ignore]` with the row id in its reason; fill them in when the row is
//! built, never delete them.

#[test]
#[ignore = "row exports.real: [real input] exports of a real .ko equal the Module.symvers lines of its build (R1, R2)"]
fn exports_real() {}

#[test]
#[ignore = "row real.versions: [real input] __versions of a real .ko equals what a loader checks against the matching Module.symvers (R1)"]
fn real_versions() {}
