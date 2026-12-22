# SigmaOS-reprepro — Current Working & Connection Status

## Component

- **Name:** SigmaOS-reprepro
- **Description:** reprepro-compatible Debian archive manager: reprepro.conf parser (top-level fields, Update/Pull stanzas), pool/first-letter layout, dists/ index paths, Release header model, includedeb/includedsc/includechanges pool copy + conf/override component resolution + Packages/Sources/Contents/Release index + pdiff regeneration + by-hash index copies (Packages + Release level) + GPG InRelease/Release.gpg signing (apt signed-by verified)
- **Manifest:** `COMPONENT.toml`
- **Agent rules:** `AGENTS.md`

## Working status

- Implementation: Rust crate (`src/lib.rs` + `src/main.rs`), real working code — no stubs.
- Verification gates: `cargo build`, `cargo test`, `cargo clippy -- -D warnings`, `cargo fmt --check`.
- Tests: AAA-pattern integration tests under `tests/`; where the component mirrors a standard Unix tool, output is verified byte-identical against the reference implementation.

## Contract

- Provides:  `reprepro`, `sigmaos-reprepro`
- Depends on:  
- Interconnect hook: `tools-sigmaos.sh`

## Connection status

- Part of the SigmaOS multi-repository component ecosystem; single `main` branch per repository.
- Cross-component wiring is declared in `COMPONENT.toml` ([contract] provides/depends_on) and exercised through `tools-sigmaos.sh`.
- Gaps and next milestones are tracked in `COMPONENT.toml` ([maturity]) and the project wiki.

## Debian-track readiness (agent guide)

This component ships as a `sigmaos-*` `.deb` in the `trixie-sigmaos` apt
overlay: `scripts/build-deb.sh` builds it, `tests/build-deb.sh` verifies
control fields/payload, and the `deb-lintian` CI job gates on lintian
errors. Open release gates before it is "ready to use" on installed
systems:

1. **Signed publish** — the `.deb` must be ingested into the
   `trixie-sigmaos` reprepro suite by `SigmaOS-pkgs-deb`
   (`publish-deb.sh`) with a maintainer-held GPG signing key
   (`SIGMAOS_DEB_SIGN_KEY` from CI secrets, never committed).
2. **Repo hosting** — the suite must be served over HTTPS and referenced
   via `SIGMAOS_DEB_REPO_URL` when building the Debian live image.
3. **Installed-system verification** — `apt install sigmaos-*` on a
   clean trixie system; `piuparts` install/upgrade and `autopkgtest`
   smoke (`--help`, exit codes) are still TODO in CI.
4. **Parity upkeep** — keep differential tests vs the reference tool
   current as Debian point releases land; bump `COMPONENT.toml`
   `next_milestone` when a gate flips.

### Maintenance & R&D (Debian-like stability)

- Track Debian `reprepro` stable releases and backport safe archive
  management semantics compatible with SigmaOS identity.
- Maintain a compatibility matrix: every index/Release/pdiff operation vs.
  Debian reference, with checksum/GPG-signature fidelity notes.
- Regression watch: run reprepro parity tests on every Debian point release
  in CI; record results in `wiki/Regression-matrix.md`.
- Research: reproducible repository metadata (deterministic Packages/Sources
  stanza ordering, `SOURCE_DATE_EPOCH`) for bit-identical apt suites.

## AI agent rules for future development

See `AGENTS.md` — it is the authoritative rule set (build/test gates, no-unsafe, AAA tests,
GPL-3.0-or-later, SigmaOS identity, no upstream references, fail-fast, secure defaults).

<!-- sigmaos-whats-next:begin -->

## What's next

- **Declared maturity:** `stable`
- **Next milestone:** rsync/tor fetch methods; `Acquire:`/`GetPubKey` keyring pinning for VerifyRelease; remaining commands (`verify`, `list`, `clearvanished`, `export`, `dumpexpire`)
- **Test evidence:** cargo test: 13 unit + 21 integration tests green (includedeb, Release checksums, -b basedir, by-hash index+Release copies, GPG signing, includedsc, includechanges, Contents indices, conf/override, pdiffs, update remote fetch via file://, Pull-stanza fetch + `pull` alias, by-hash index negotiation, VerifyRelease yes/ifpossible, CheckValidUntil expiry); apt-get update/install verified signed repo via signed-by keyring; clippy -D warnings clean; fmt clean; tests/build-deb.sh PASS (.deb pack)
- Declared next milestone: rsync/tor fetch methods; `Acquire:`/`GetPubKey` keyring pinning for VerifyRelease; remaining commands (`verify`, `list`, `clearvanished`, `export`, `dumpexpire`)
- Regression-watch: keep parity audits green, respond to fleet issues, and document behavior changes in `wiki/`.
- Agent entry points: `AGENTS.md` (rules), `STATUS.md` (current state + fleet connections), `COMPONENT.toml` (contract), `wiki/` (full docs).

<!-- sigmaos-whats-next:end -->
