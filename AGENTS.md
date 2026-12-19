# Instructions for coding agents

`kmodkit` is a Rust crate (edition 2024, MSRV 1.85): a read-only, sans-I/O reader for Linux loadable kernel modules. This file
takes precedence over `D:\code\AGENTS.md` for work in this project. Read `docs/layout.md` before adding modules.

Read in this order: `PLAN.md` (scope and boundaries), `ROADMAP.md` (the obligation matrix, the owner decisions, the real inputs
needed), `docs/sources.md` (every source, its tag, and the version boundaries), `docs/facts-modules.md` (the facts the rows
cite). The project is not registered in `PORTFOLIO.md` or `projecthub`; the coordinator does that.

As of 2026-12-05 the research (M0) and M1 and M2 are done: the module file, `.modinfo`, `__versions` and the extended pair,
the signature trailer, compressed-module identification, `Module.symvers`, the CRC explanation and the depmod text files (22
`[ok]` rows, each checked by mutation). Exports of a `.ko` (x86-64, arm64), the binary depmod indexes and the built-in module files
followed on 2026-12-13. On 2026-12-16 they were checked against 924 real 6.6 x86-64 modules (ROADMAP, "Real-module runs"); signed and compressed variants were made from them on 2026-12-19; a distribution-built module and arm64 are still unseen.

## Commands

Run these from this directory; all four must pass before a change is done.

    cargo fmt --check
    cargo clippy --all-targets -- -D warnings
    cargo test
    cargo doc --no-deps          # with RUSTDOCFLAGS=-D warnings

`python -m projecthub shells verify --rust D:/code/kmodkit` runs the gate set in one pass.
Never add a real module, `Module.symvers` or kernel file to the repository; `cargo package --list` must show text only.

## Invariants

- **No layout, number, magic or section name from memory.** Every offset, magic, section name and version boundary comes from a
  source recorded in `docs/sources.md`, and the row's Anchor cites it. Kernel facts were read at pinned tags; if you need
  another tag, fetch it and record it. Do not trust a layout in this file or in a neighbour's without its source.
- **One owner per fact.** `struct kernel_symbol` and the CRC storage history are `vmlinuxkit`'s (`../vmlinuxkit/docs/facts-kallsyms.md`
  §2), ELF structure is `elfreader`'s, signature verification is `sbkit`'s. Cross-reference, never restate.
- **Original code only.** The kernel and kmod are GPL or LGPL: reading them to understand a structure is allowed, copying or
  wrapping any of it is not. Error strings are this crate's own.
- **Hostile input.** No count, offset or length from a file sizes an allocation or a loop before it is checked against the file
  and a cap (`MAX_SECTIONS`, `MAX_ENTRIES`, `MAX_VERSIONS`). A reader never panics on any bytes; every module reader has a test
  that truncates and mutates a valid module.
- **Read-only, sans-I/O, no decompressors.** The caller supplies bytes and a decompressor. Nothing is loaded, verified or written.
- **Heuristic rows** (none today; the stripped-table work is in `vmlinuxkit`) are validated three ways, as in
  `../vmlinuxkit/ROADMAP.md`, and a heuristic row is not `[ok]` on the synthetic check alone.
- **The matrix and the code agree.** Rows are `Status | Obligation | Anchor | Test`; a row is `[ok]` only when the tests it names
  exist and would fail if the behaviour regressed (break the code once, watch it fail, revert). Tests for unbuilt rows are
  `#[ignore]` stubs in `tests/blocked.rs` whose reason names the row id; fill them in, never delete.
- **Test emitters are independent.** `tests/common/mod.rs` writes modules from `docs/facts-modules.md`; it must not call the
  crate's readers or share constants with them.
- `unsafe` is forbidden by the lint table in `Cargo.toml`; do not relax it to make something compile.
- Never run `cargo fmt` or `cargo clippy --fix` outside this directory.
- Do not raise `rust-version` without updating `clippy.toml`, `docs/msrv.md` and CI together.
- Do not add a dependency without saying why in the commit message (there is none).
- Do not publish, tag `v*`, create a GitHub repository, push, or change visibility without the owner's explicit word in chat.
- Write scratch output outside the repository; `git add -A` will commit it.
- Do not delete a markdown heading; the pre-commit hook refuses it.
- Commit messages carry no AI attribution trailer.
