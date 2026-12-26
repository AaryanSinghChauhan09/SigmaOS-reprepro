# AGENTS.md — SigmaOS-reprepro

## Build & Test

```sh
cargo build
cargo test
cargo clippy -- -D warnings
cargo fmt --check
```

## Rules

- No unsafe code (`#![forbid(unsafe_code)]`).
- No hardcoded secrets — env vars or secret manager only.
- GPL-3.0-or-later. SigmaOS identity only; no upstream project references.
- Single `main` branch; tests follow AAA pattern.
- Component manifest: `COMPONENT.toml`. Interconnect: `tools-sigmaos.sh`.
- NO DEMO & NO STUB — real working code only.

## Component notes

- `parse_conf`: reprepro.conf top-level `Key: value` fields (quoted
  strings, `#` comments), `[section]` update/pull stanzas; pull/update
  classification is order-independent (reclassified after parse).
- Layout: `pool_prefix` implements Debian's 1/2/3/x prefix rules;
  `index_paths` enumerates the full `dists/` tree for a parsed conf.
- `includedeb` (`src/includedeb.rs`): copies `.deb`s into
  `pool/<component>/<prefix>/<source-name>/` via `dpkg-deb -f` control
  extraction, validates arch against `Architectures:`, then regenerates
  `dists/<codename>/<component>/binary-<arch>/Packages[.gz]` (md5/sha1/
  sha256 via coreutils, `gzip -n` for .gz, dpkg version ordering for
  sort), plus `by-hash/<ALGO>/<hash>` copies of `Packages`/`Packages.gz`
  (rebuilt wholesale each run); `release_byhash` does the same for `Release`/`InRelease`/`Release.gpg` under `dists/<codename>/by-hash/`. Component: `-C` wins, else
  single-component conf; `arch:all` debs enter every arch index.
  `includedsc` (`src/includedsc.rs`) ingests `.dsc` + md5-verified payload files into `pool/` and regenerates `Sources`/`Sources.gz` + `source/by-hash/`; `includechanges` shares the same ingestion path for `.changes` upload sets; `Contents-<arch>` indices generate when `Contents: Contents` is set (flat path→section/pkg table); `conf/override` deb822 stanzas resolve component selection when `-C` is absent on multi-component confs; pdiffs (`<name>.diff.gz` unified diffs) generate on index change when `Pdiffs:` is set; `update`/`pull` (`src/update.rs`) fetch `[Update]` and `[Pull]` stanza sources — Release/Packages/Sources indices and pool payloads via curl or `file://` — then regenerates local indices. Index fetch negotiates `by-hash/<ALGO>/<hash>` locations advertised by the remote `Release` checksum sections before falling back to plain names; `VerifyRelease:` (`yes`/`succeed`/`unless-positive`/`ifpossible`/`no`) drives `gpg --batch --verify` of `InRelease` or `Release.gpg`+`Release` (GNUPGHOME honored); `CheckValidUntil:` validates `Valid-Until:` via the system `date` tool; `SignWith`
  keys trigger InRelease/Release.gpg signing via `gpg --batch`.

## Repository Skill

- Read `.agents/skills/sigmaos-reprepro-maintenance/SKILL.md` before changing code, tests, manifests, or documentation.
- Also load `~/.agents/skills/sigmaos-universal-component-maintenance/SKILL.md` (universal rules for all SigmaOS repos).
- Also load `~/.agents/skills/sigmaos-engineering-principles-extended/SKILL.md` (domain-specific rules).
- Also load `.agents/skills/sigmaos-debian-mint-parity/SKILL.md`, `.agents/skills/sigmaos-testing-and-verification/SKILL.md`, and `.agents/skills/sigmaos-docs-wiki-and-security/SKILL.md`.

## Debian / Mint Track (Stability & Packaging)

- [ ] Signed .deb publish into trixie-sigmaos via SigmaOS-pkgs-deb/scripts/publish-deb.sh
- [ ] Installed-system verification on clean trixie: apt install sigmaos-reprepro
- [ ] Output byte-identical to Debian reference implementation on trixie

Maintenance & R&D (Debian-like stability):

- Track Debian stable releases and backport safe semantics compatible with SigmaOS identity.
- Maintain a compatibility matrix: every flag/option vs. Debian reference behavior.
- Regression watch: run differential tests on every Debian point release in CI; record results in wiki/Regression-matrix.md.
