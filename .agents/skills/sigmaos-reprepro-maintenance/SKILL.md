---
name: sigmaos-reprepro-maintenance
description: Maintenance rules, current status, competitor gap analysis, and verification gates for SigmaOS-reprepro.
---

# SigmaOS-reprepro — Component Maintenance Skill

Use this skill whenever modifying `SigmaOS-reprepro` code, tests, manifests, or documentation.

## 1. Component Identity

| Field | Value |
|-------|-------|
| **Name** | `SigmaOS-reprepro` |
| **Kebab** | `reprepro` |
| **Description** | reprepro-compatible Debian archive manager: reprepro.conf parser (top-level fields, Update/Pull stanzas), pool/first-letter layout, dists/ index paths, Release header model, includedeb/includedsc/includechanges pool copy + conf/override component resolution + Packages/Sources/Contents/Release index + pdiff regeneration + by-hash index copies (Packages + Release level) + GPG InRelease/Release.gpg signing (apt signed-by verified); update/pull fetch of [Update]+[Pull] stanzas with by-hash index negotiation, VerifyRelease GPG verification (InRelease/Release.gpg via gpg --batch, GNUPGHOME), and CheckValidUntil expiry checks |
| **Version** | 0.1.0 |
| **Kind** | library |
| **Category** | packaging |
| **Language** | unknown |
| **License** | GPL-3.0-or-later |
| **Tier** | Not declared in COMPONENT.toml |
| **Provides** | "reprepro", "sigmaos-reprepro" |
| **Depends on** | None declared |

## 2. Current Status

- **Working State:** Implemented — see STATUS.md
- **Maturity:** stable
- **Test Evidence:** 34 cargo tests green (13 unit + 21 integration: includedeb, includedsc, includechanges, Contents, conf/override, pdiffs, Release checksums/by-hash, GPG sign+verify paths, update/pull fetch, by-hash negotiation, VerifyRelease yes/ifpossible, CheckValidUntil); see STATUS.md for verification evidence
- **Next Milestone:** rsync/tor fetch methods; Acquire:/GetPubKey keyring pinning; remaining commands (verify, list, clearvanished, export, dumpexpire) — see STATUS.md §1 and wiki REMAINING_WORK.md backlog
- **CI Workflows:** see .github/workflows/
- **Git State:** `main`; clean after commit

## 3. Rules & Guidelines

### 3.1 Non-Negotiable Directives (all SigmaOS repos)

- **SigmaOS Identity Only:** No upstream distro names, trademarks, or project references in shipped code, CLI output, comments, or UI strings. Internal skills and gap matrices may name competitors for benchmarking only.
- **No Demo, No Stub:** Every scaffold, `todo!()`, `unimplemented!()`, or dummy output must be real, tested, production-ready code before the work is considered done.
- **No Unsafe Code:** Rust crates enforce `#![forbid(unsafe_code)]` at the crate root. Exceptions only for kernel/driver/FFI crates with explicit, justified, reviewed `unsafe` blocks.
- **GPL-3.0-or-later:** All SigmaOS components carry `GPL-3.0-or-later`. Never introduce an incompatible license or strip license headers.
- **Zero Hardcoded Secrets:** No API keys, tokens, passwords, or private keys in source, configuration files, or logs. Use environment variables or `SigmaOS-secret-manager`.

### 3.2 Component-Specific Rules

### Debian-Specific Rules
- **deb822 Compliance:** Preserve field ordering and continuation-line folding (space/tab) in `.sources` and control files; synthesize MD5sum/SHA1/SHA256/Size checksums cleanly.
- **dpkg Parity:** Maintain differential test parity with dpkg 1.22 / apt 2.x; never use `SKIP` checksums in PKGBUILDs — replace with real `sha256sums`.
- **Reproducible Builds:** Record SOURCE_DATE_EPOCH, snapshot.debian.org timestamps, and dpkg-query/apt-cache policy manifests; eliminate timestamp nondeterminism in ar/tar/squashfs/xorriso outputs.
- **Rootfs Bootstrap:** Support cross-architecture rootfs bootstrapping via qemu-*-static user-mode staging when host != target architecture.
- **debconf Protocol:** Implement frontend/backend wire protocol, selections store, question database; support template expansion and gettext.
- **Clean-Room Packaging:** Build .deb packages in clean chroots (sbuild/pbuilder/mmdebstrap); mandatory lintian, piuparts, autopkgtest gates.
- **Signed Archives:** Use signed-by keyrings; never use deprecated apt-key; manage trixie-sigmaos via reprepro/aptly with GPG-signed InRelease.
- **Installer Parity:** Support declarative unattended preseed, automatic UEFI+BIOS detection, LUKS2 encryption, guided/manual partitioning; destructive ops default to --dry-run.

### 3.3 Build & Test Commands

```sh
./tools-sigmaos.sh check
```

## 4. Competitor Gap Analysis

Compare this component against open-source operating system equivalents. Never surface competitor names in shipped code or UI — use them only in internal skills, gap matrices, and wiki benchmarks.

| Competitor OS | Equivalent Feature | SigmaOS Status | Gap | Action |
|---------------|-------------------|----------------|-----|--------|
| Open-source OS equivalent | Core functionality | See STATUS.md | No competitor gap analysis recorded | Complete gap analysis for this component |

## 5. Verification Gate (before any commit)

```sh
./tools-sigmaos.sh check
```

For `[contract]` (`provides` / `depends_on`) changes, also run:
```sh
make verify   # in sigmaos-work/SigmaOS/
```

## 6. Fleet Sync Requirements

- Keep `COMPONENT.toml` truthful: `description` must not be a placeholder, `provides` and `depends_on` must be accurate.
- Keep `AGENTS.md` current — must reference this skill and build/test commands.
- Keep `tools-sigmaos.sh` functional (`info`, `test`, `build`, `check`, `status` commands).
- Keep `wiki/` free of `$comp` placeholders; sync to GitHub Wiki (`SigmaOS.wiki.git`).
- Keep `STATUS.md` dated and accurate.
- Run `make verify` in `sigmaos-work/SigmaOS/` when `[contract]` fields change.

## 7. How to Apply This Skill

AI agents must load this skill before modifying `SigmaOS-reprepro`:

```
Load: ~/.agents/skills/sigmaos-universal-component-maintenance/SKILL.md
Load: ~/.agents/skills/sigmaos-engineering-principles-extended/SKILL.md
Load: .agents/skills/sigmaos-reprepro-maintenance/SKILL.md
Load: skills/sigmaos-reprepro-maintenance/SKILL.md   (alternate path)
```

For domain-specific rules (Debian packaging, kernel development, desktop GUI, network protocols, security/auth, storage/filesystem), also load the matching domain skill from `~/.agents/skills/`.
