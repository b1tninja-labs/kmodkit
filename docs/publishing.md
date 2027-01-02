# Publishing kmodkit to crates.io

0.1.0 is on crates.io (2026-12-05 20:54 UTC, published by the owner's account from commit `c3ff953`, no tag). The release
workflow has not run. The decision to publish is the owner's.
This page prepares the setup so that a later release is a tag push. It follows `vhdkit`'s and `vmlinuxkit`'s `docs/publishing.md`.
Trusted Publishing facts: <https://crates.io/docs/trusted-publishing> (RFC 3691 is the design); re-read it before relying on a
detail.

## What is published

One package, `kmodkit`, no dependencies. `cargo package --list` shows `src/**`, `tests/**`, `README.md`, `CHANGELOG.md`,
`LICENSE`, `PLAN.md`, `ROADMAP.md`, `docs/layout.md`, `docs/msrv.md`, `docs/sources.md`, `docs/facts-modules.md`,
`docs/publishing.md`, `docs/real-*.md`, `tools/**` and the tool configuration. Not shipped: `AGENTS.md`, `CONTRIBUTING.md`, `.github`. No module, kernel
file or `Module.symvers` ships: the tests build their modules in code.

## One-time setup, in order

1. (Done 2026-12-05) The name was free: `python -m projecthub shells names kmodkit --crates`.
2. (Done 2026-12-05) `publish = false` is removed; the owner still decides when to tag.
3. (Done 2026-12-05) 0.1.0 is published. A token never enters the repository or an agent session.
4. On crates.io: Settings, Trusted Publishing, GitHub: owner `b1tninja-labs`, repository `kmodkit`, workflow `release.yml`,
   environment `release`.
5. On GitHub: Settings, Environments, `release`, with required reviewers.
6. Revoke the first API token once Trusted Publishing works.

Whether steps 4 and 6 are done is not recorded here; check crates.io before tagging.

## A release

Bump `version` in `Cargo.toml`, update `CHANGELOG.md`, commit, tag `v<version>` and push the tag. The workflow checks the tag
against the version, runs the checks of `ci`, waits for the `release` approval, then publishes. A published version cannot be
deleted, only yanked.

## Pinned actions

`release.yml` pins `actions/checkout` v6, `rust-lang/crates-io-auth-action` v1.0.6 and `dtolnay/rust-toolchain` by commit,
copied from `vhdkit` (not re-verified here). `ci.yml` pins the same commits.
