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
```

Default conf path: `reprepro.conf` in the working directory.

## See Also

- SigmaOS-apt-ftparchive — Packages/Release index generation
- SigmaOS-debtags — tag database tooling
- SigmaOS-dpkg — dpkg status database model
