# SigmaOS-reprepro Component Wiki

reprepro-compatible Debian archive manager: reprepro.conf parser (top-level fields, Update/Pull stanzas), pool/first-letter layout, dists/ index paths, Release header model, includedeb/includedsc/includechanges pool copy + conf/override component resolution + Packages/Sources/Contents/Release index + pdiff regeneration + by-hash index copies (Packages + Release level) + GPG InRelease/Release.gpg signing (apt signed-by verified)

## Overview

SigmaOS-reprepro is a SigmaOS component. **Kind:** library · **Category:** packaging

**Provides:** `reprepro`, `sigmaos-reprepro`

**Depends on:** (none)

**License:** GPL-3.0-or-later · **Maturity:** stable

**Test evidence:** cargo test: 13 unit + 16 integration tests green (includedeb, Release checksums, -b basedir, by-hash index+Release copies, GPG signing, includedsc, includechanges, Contents indices, conf/override, pdiffs, update remote fetch via file://); apt-get update/install verified signed repo via signed-by keyring; clippy -D warnings clean; fmt clean; tests/build-deb.sh PASS (.deb pack)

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

**Next milestone:** pull (local repo copy); VerifyRelease GPG checking on update; by-hash index negotiation

## See Also

- [Home](Home.md)
- [SigmaOS connector](https://github.com/AaryanSinghChauhan09/SigmaOS) — fleet registry and hub

---

*This page summarizes registry metadata; implementation details are established from the component repository's source, CI, and release evidence.*
