# SigmaOS-reprepro

`reprepro`-compatible Debian archive manager for SigmaOS: parses
`reprepro.conf`/`distributions` configs and builds the `pool/` +
`dists/` layout that `apt` consumes — a local, scriptable replacement
for the publish side of the `trixie-sigmaos` overlay.

## What it does

- **Conf parsing** — top-level fields (`Codename`, `Components`,
  `Architectures`, `Origin`, `Label`, `SignWith`, `Contents`, `Pdiffs`,
  `Update:`/`Pull:`) plus `[section]` update/pull stanzas; pull/update
  classification is order-independent.
- **`includedeb`** — copies `.deb`s into `pool/<component>/<prefix>/<source>/`
  (Debian first-letter prefix rules), validates arch, then regenerates
  `Packages`/`Packages.gz` per component/arch (`arch:all` lands in every
  arch index) with md5/sha1/sha256 checksums and dpkg version ordering.
- **`includedsc` / `includechanges`** — ingest `.dsc`+payloads and
  `.changes` upload sets (md5-verified) into `pool/`, regenerate
  `Sources`/`Sources.gz` and `Packages` indices.
- **`Contents-<arch>`** — generated when the conf sets `Contents: Contents`.
- **by-hash** — index-level (`binary-<arch>/by-hash/`, `source/by-hash/`)
  and Release-level (`dists/<codename>/by-hash/`) copies for
  `Packages`, `Sources`, `Contents`, `Release`, `InRelease`, `Release.gpg`.
- **pdiffs** — `<name>.diff.gz` unified diffs on index change when
  `Pdiffs:` is enabled (default).
- **`conf/override`** — deb822 `Package:`/`Source:` → `Component:` stanzas
  for multi-component repos without `-C`.
- **`sign`** — `InRelease` (clearsign) + `Release.gpg` (detached) via
  `gpg --batch` when `SignWith:` is set; `.<key>` variants for extra keys.
- **`update`** — fetches `[Update]` stanza sources (`http`/`https`/`ftp`
  via curl, `file://`/local) — Release/Packages/Sources indices and pool
  payloads — then regenerates local indices.

Verified end-to-end: `apt-get update`/`install` against a `file://` and
`signed-by` keyring repo accepts the generated archive.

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

Default conf path: `reprepro.conf` in the working directory; `-b DIR`
selects `DIR/conf/distributions` (or `DIR/reprepro.conf`) — the same
basedir layout `SigmaOS-pkgs-deb` uses.

## Packaging

`scripts/build-deb.sh` builds the binary with cargo and packs it as
`sigmaos-reprepro_<ver>_<arch>.deb` for the `trixie-sigmaos` overlay.
The binary installs as `/usr/bin/sigmaos-reprepro` — deliberately **not**
`/usr/bin/reprepro` — so it cannot collide with the reprepro package.
`tests/build-deb.sh` verifies the package.

## Verification

```sh
cargo fmt --check && cargo clippy --all-targets -- -D warnings
cargo test
bash tests/build-deb.sh
```

## Readiness & known gaps

- **Open parity items:** `pull` (repo-to-repo copy), `VerifyRelease`
  GPG checking on `update`, by-hash index negotiation with remotes.
- **Release gates:** signed publish into `trixie-sigmaos` via
  `SigmaOS-pkgs-deb`, HTTPS hosting via `SIGMAOS_DEB_REPO_URL`,
  installed-system verification — see `STATUS.md` "Debian-track
  readiness".

## For AI agents

- Read `.agents/skills/sigmaos-reprepro-maintenance/SKILL.md` before
  changing code, tests, manifests, or docs.
- Index ordering uses the dpkg version comparator — extend fixtures in
  `tests/` when adding flags; keep stdout/stderr/rc faithful to the
  reference tool's diagnostics.
- Keep `COMPONENT.toml` `next_milestone` and `STATUS.md` truthful.

## Maintenance & R&D (Debian-like stability)

- Track Debian `reprepro` stable releases and backport safe archive management semantics compatible with SigmaOS identity.
- Maintain a compatibility matrix: every index/Release/pdiff operation vs. Debian reference, with checksum/GPG-signature fidelity notes.
- Regression watch: run reprepro parity tests on every Debian point release in CI; record results in `wiki/Regression-matrix.md`.
- Research: reproducible repository metadata (deterministic Packages/Sources stanza ordering, `SOURCE_DATE_EPOCH`) for bit-identical apt suites.

## See Also

- [reprepro Component Wiki](reprepro_Wiki.md)
- [SigmaOS-pkgs-deb](https://github.com/AaryanSinghChauhan09/SigmaOS-pkgs-deb) — consumer/publish pipeline
- [SigmaOS-apt-ftparchive](https://github.com/AaryanSinghChauhan09/SigmaOS-apt-ftparchive) — Packages/Release index generation
- [SigmaOS-dpkg](https://github.com/AaryanSinghChauhan09/SigmaOS-dpkg) — `.deb` ar parsing

