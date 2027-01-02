# SigmaOS-reprepro

reprepro-compatible Debian archive manager: reprepro.conf parser (top-level fields, Update/Pull stanzas), pool/first-letter layout, dists/ index paths, Release header model, includedeb/includedsc/includechanges pool copy + conf/override component resolution + Packages/Sources/Contents/Release index + pdiff regeneration + by-hash index copies (Packages + Release level) + GPG InRelease/Release.gpg signing (apt signed-by verified)

**Status:** Stable · rust · GPL-3.0-or-later

## Component Contract

- **Provides:** `reprepro`, `sigmaos-reprepro`
- **Depends on:** none declared
- **Test evidence:** `cargo test: 13 unit + 21 integration tests green (includedeb, Release checksums, -b basedir, by-hash index+Release copies, GPG signing, includedsc, includechanges, Contents indices, conf/override, pdiffs, update remote fetch via file://, Pull-stanza fetch + pull alias, by-hash index negotiation, VerifyRelease yes/ifpossible, CheckValidUntil expiry); apt-get update/install verified signed repo via signed-by keyring; clippy -D warnings clean; fmt clean; tests/build-deb.sh PASS (.deb pack)`
- **Next milestone:** rsync/tor fetch methods; Acquire:/GetPubKey keyring pinning for VerifyRelease; remaining commands (verify, list, clearvanished, export, dumpexpire)

## Modules

- `includedeb`
- `includedsc`
- `update`

## Overview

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

*See `../README.md` for full documentation.*

## See Also

- [Repository](https://github.com/AaryanSinghChauhan09/SigmaOS-reprepro)
- [README](../README.md) · [AGENTS](../AGENTS.md) · [COMPONENT.toml](../COMPONENT.toml)
- [SigmaOS Fleet Registry](https://github.com/AaryanSinghChauhan09/SigmaOS)
- [SigmaOS Documentation](https://github.com/AaryanSinghChauhan09/SigmaOS/wiki)
