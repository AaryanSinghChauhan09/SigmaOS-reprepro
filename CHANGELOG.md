# Changelog

## Unreleased

### Added

- Add `update` command: fetch remote [Update] sources into the repo (2026-12-20, `a5f56f8`)
- ship changelog.Debian.gz in .deb payload (2026-12-20, `2871223`)
- pdiffs for Packages/Sources/Contents indices (2026-12-20, `d3fff97`)
- conf/override component resolution for include commands (2026-12-20, `a8053c4`)
- generate Contents-<arch> indices when conf enables Contents (2026-12-20, `1ce90c1`)
- add includechanges for .changes upload-set ingestion (2026-12-20, `0a4c480`)
- add includedsc for .dsc ingestion and Sources index regeneration (2026-12-20, `4f773da`)
- emit Release-level by-hash copies for signed/unsigned repos (2026-12-20, `c3fd6de`)
- emit by-hash index copies for Packages/Packages.gz (2026-12-20, `f2433c1`)
- add sigmaos-reprepro .deb packaging for the Debian overlay (2026-12-20, `6a9cfe4`)
- sign Release -> InRelease/Release.gpg when SignWith is set (2026-12-20, `e6d9c86`)
- regenerate dists Release with MD5Sum/SHA1/SHA256 sections (2026-12-20, `45d63a5`)
- add -b/--basedir matching reprepro's repo-root interface (2026-12-19, `e0e85f6`)
- implement includedeb — pool copy + Packages index regeneration (2026-12-19, `732e62a`)

### Fixed

- strip ELF payload and repair changelog test (2026-12-20, `02d9abe`)
- reference common-licenses/GPL-3 in copyright (2026-12-20, `3e031b9`)

### Changed

- Initial component: SigmaOS-reprepro (2026-12-09, `9388f38`)
