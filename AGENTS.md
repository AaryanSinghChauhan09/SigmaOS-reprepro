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

## Repository Skill

- Read `.agents/skills/sigmaos-reprepro-maintenance/SKILL.md` before changing code, tests, manifests, or documentation.
