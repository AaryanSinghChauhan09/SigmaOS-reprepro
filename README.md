# SigmaOS-reprepro

Category: packaging
Kind: library
Language: Rust

`reprepro`-compatible Debian archive management model for SigmaOS. Parses
`reprepro.conf` — top-level fields (`Codename`, `Components`,
`Architectures`, `Origin`, `Label`, `SignWith`, `Contents`, `Pdiffs`,
`Update:`/`Pull:` declarations) plus `[section]` update/pull stanzas
(`Method`, `URIs`, `Suites`, `Components`, `Architectures`, extra keys) —
and computes the on-disk archive layout apt consumes:

- `pool/<component>/<prefix>/<source-name>/<file>` with Debian's
  first-letter prefix rules (1→`1`, 2→`2`, 3→`3/x`, else `x`)
- `dists/<codename>/<component>/binary-<arch>/Packages.gz`,
  `source/Sources.gz`, `Contents-<arch>.gz`, `by-hash/` paths
- `dists/<codename>/Release` header fields

## Usage

```sh
reprepro show [--conf=FILE]     # parse summary
reprepro indices [--conf=FILE]  # every index path the repo should contain
reprepro release [--conf=FILE]  # Release header fields
reprepro pool COMPONENT NAME FILE
reprepro [-b DIR] [-C comp] [-A arch] includedeb CODEBIENAME DEB...
reprepro [-b DIR] [-C comp] includedsc CODEBIENAME DSC...
reprepro [-b DIR] [-C comp] includechanges CODEBIENAME CHANGES...
reprepro sign CODEBIENAME
reprepro update [CODEBIENAME]
```

`includedeb` copies each `.deb` into `pool/<component>/<prefix>/<name>/`
(component: `-C` wins, else the single configured component, else
`conf/override` `Package:`/`Source:` → `Component:` stanzas; arch and
`Architectures:` validated), then regenerates
`dists/<codename>/<component>/binary-<arch>/Packages` + `Packages.gz`
for every affected component/arch — `arch:all` debs land in each arch
index — and regenerates `dists/<codename>/Release` with `MD5Sum`/`SHA1`/
`SHA256` sections over all index files. The result is apt-consumable
(verified with `apt-get update`/`install` against a `file://` repo).
When the conf sets `SignWith:`, `includedeb` also produces `InRelease`
(clearsign) and `Release.gpg` (detached) via `gpg --batch`; extra keys
get `.<key>`-suffixed variants. `reprepro sign CODEBIENAME` re-signs an
existing `Release`. `by-hash/` copies are generated for `Packages`/`Packages.gz`/`Sources`/`Sources.gz` indices and for `Release`/`InRelease`/`Release.gpg`; `includedsc` ingests `.dsc` files (+ md5-verified payloads) into `pool/` and regenerates `Sources` indices. `includechanges` ingests `.changes` upload sets (deb+dsc+tarballs, md5-verified) into `pool/` and regenerates `Packages`+`Sources`; `Contents-<arch>` indices are generated when the conf sets `Contents: Contents`. When
`Pdiffs:` is enabled (the default), each index regeneration also writes
`<name>.diff.gz` — a gzipped unified diff of the previous index — and
removes it when the index is unchanged. `update [CODEBIENAME]` fetches
`[Update]` stanza sources (`http`/`https`/`ftp` via curl, `file://`/local
paths): it downloads the remote `Release` (honoring `Codename:`/`Components:`/
`Architectures:`), pulls every `Filename:` pool payload and `Sources`
`.dsc`+`Files:` payload into `pool/`, then regenerates `Packages`/`Sources`
indices, `Release`, by-hash copies, and pdiffs locally. `pull` (local
reprepro-to-reprepro copy) is not yet implemented. `conf/override` deb822 stanzas (`Package:`/`Source:` →
`Component:`) drive component selection when `-C` is absent and the conf
lists multiple components. Verified: `apt-get update`/`install` against a `signed-by`
keyring accepts the signed repo.

Default conf path: `reprepro.conf` in the working directory; `-b DIR` selects `DIR/conf/distributions` (or `DIR/reprepro.conf`), matching the reprepro basedir layout used by `SigmaOS-pkgs-deb`.

## Packaging

`scripts/build-deb.sh` builds the binary with cargo and packs it as
`sigmaos-reprepro_<ver>_<arch>.deb` via `dpkg-deb` for the SigmaOS Debian
overlay (`SigmaOS-pkgs-deb`, suite `trixie-sigmaos`). The binary
installs as `/usr/bin/sigmaos-reprepro` — deliberately **not**
`/usr/bin/reprepro` — so it cannot collide with the reprepro package.
`tests/build-deb.sh` verifies the package. Flags: `--debug`,
`--output=DIR`, `--version=VER` (default `0.1.0-1` from `Cargo.toml`).

## What's next

- Declared next milestone: rsync/tor fetch methods; Acquire:/GetPubKey keyring pinning for VerifyRelease; remaining commands (verify, list, clearvanished, export, dumpexpire)
- Regression-watch: keep parity audits green, respond to fleet issues, and document behavior changes in `wiki/`.
- Agent entry points: `AGENTS.md` (rules), `STATUS.md` (current state + fleet connections), `COMPONENT.toml` (contract), `wiki/` (full docs).

## See Also

- SigmaOS-apt-ftparchive — Packages/Release index generation
- SigmaOS-debtags — tag database tooling
- SigmaOS-dpkg — dpkg status database model
