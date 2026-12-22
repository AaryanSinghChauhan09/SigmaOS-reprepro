# SigmaOS-reprepro Component Wiki

reprepro-compatible Debian archive manager: reprepro.conf parser (top-level fields, Update/Pull stanzas), pool/first-letter layout, dists/ index paths, Release header model, includedeb/includedsc/includechanges pool copy + conf/override component resolution + Packages/Sources/Contents/Release index + pdiff regeneration + by-hash index copies (Packages + Release level) + GPG InRelease/Release.gpg signing (apt signed-by verified)

## Overview

SigmaOS-reprepro is a SigmaOS component. **Kind:** library · **Category:** packaging

**Provides:** `reprepro`, `sigmaos-reprepro`

**Depends on:** (none)

**License:** GPL-3.0-or-later · **Maturity:** stable

**Test evidence:** cargo test: 13 unit + 21 integration tests green (includedeb, Release checksums, -b basedir, by-hash index+Release copies, GPG signing, includedsc, includechanges, Contents indices, conf/override, pdiffs, update remote fetch via file://, Pull-stanza fetch + `pull` alias, by-hash index negotiation, VerifyRelease yes/ifpossible, CheckValidUntil expiry); apt-get update/install verified signed repo via signed-by keyring; clippy -D warnings clean; fmt clean; tests/build-deb.sh PASS (.deb pack)

## Engineering principles

SigmaOS components follow fleet-wide rules: single responsibility,
fail-fast errors, secure defaults, SOLID/GRASP, DRY/KISS/YAGNI,
AAA + FIRST testing, SigmaOS identity only, GPL-3.0-or-later, and
`#![forbid(unsafe_code)]` outside kernel/driver modules.

## Development & verification

Run the build/test/lint gates before committing:

```sh
cargo build
cargo test
cargo clippy -- -D warnings
cargo fmt --check
```

See `AGENTS.md` and `COMPONENT.toml` for the full contract and agent rules.

## Roadmap

**Next milestone:** rsync/tor fetch methods; `Acquire:`/`GetPubKey` keyring pinning for VerifyRelease; remaining commands (`verify`, `list`, `clearvanished`, `export`, `dumpexpire`)

## Debian-Track Readiness (Debian/Mint-style stability)

- [ ] Signed publish into `trixie-sigmaos` via `SigmaOS-pkgs-deb` (maintainer GPG key `SIGMAOS_DEB_SIGN_KEY` from CI secrets).
- [ ] Repo served over HTTPS at `SIGMAOS_DEB_REPO_URL`; referenced when building the Debian live image.
- [ ] Installed-system verification on clean trixie: `apt install sigmaos-reprepro`; `piuparts` install/upgrade and `autopkgtest` smoke green in CI.
- [ ] Differential tests vs Debian `reprepro` current as point releases land; bump `COMPONENT.toml` `next_milestone` when a gate flips.

## Maintenance & R&D (Debian-like stability)

- Track Debian `reprepro` stable releases and backport safe archive management semantics compatible with SigmaOS identity.
- Maintain a compatibility matrix: every index/Release/pdiff operation vs. Debian reference, with checksum/GPG-signature fidelity notes.
- Regression watch: run reprepro parity tests on every Debian point release in CI; record results in `wiki/Regression-matrix.md`.
- Research: reproducible repository metadata (deterministic Packages/Sources stanza ordering, `SOURCE_DATE_EPOCH`) for bit-identical apt suites.

## See Also

- [Home](Home.md)
- [SigmaOS connector](https://github.com/AaryanSinghChauhan09/SigmaOS) — fleet registry and hub

---

*This page summarizes registry metadata; implementation details are established from the component repository's source, CI, and release evidence.*
