// SPDX-License-Identifier: GPL-3.0-or-later
//! `update` support: fetch remote `dists/` indices and `pool/` payloads
//! declared by `[Update]` conf stanzas, then regenerate local indices.
//!
//! Scope notes vs. upstream reprepro:
//! - Fetch methods: `http`/`https`/`ftp` via `curl`; `file`/`copy`/local
//!   paths via filesystem copy or `file://` curl. No rsync, no tor.
//! - Release verification: `VerifyRelease:` stanza fields drive GPG
//!   checking of `InRelease` (clearsigned) or `Release.gpg`+`Release`
//!   (detached) via `gpg --batch`, honoring `GNUPGHOME`. Values:
//!   `yes`/`succeed` fail on any verification problem, `unless-positive`
//!   fails only on a bad signature, `ifpossible` warns and continues,
//!   `no`/absent skips verification (unsigned/self-signed overlays).
//!   `CheckValidUntil:` validates the Release `Valid-Until:` field via
//!   the system `date` tool.
//! - Index files are fetched by-hash first when the remote `Release`
//!   checksum sections (`MD5Sum:`/`SHA1:`/`SHA256:`/`SHA512:`) name a
//!   hash for them — `by-hash/<ALGO>/<hash>` — falling back to the
//!   plain `Packages.gz`/`Sources.gz` names. This is the same
//!   negotiation apt performs against hash-capable archives.
//! - `.dsc` payloads are located by `<source>_<version>.dsc` candidate
//!   names (epoch-stripped and raw variants); upstream tarballs and
//!   other `Files:`-listed payloads come from the `Sources` stanza.
//! - Pool files already present are skipped (no hash comparison).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::includedeb::{finish_distribution, regenerate_packages_index, IncludeError};
use crate::includedsc::regenerate_sources_index;
use crate::{Conf, Pull, Update};

/// Run `reprepro update [CODEBIENAME]` (alias `pull`): apply every
/// matching `[Update]`/`[Pull]` stanza (or only those whose fetched
/// `Codename:` matches the filter). In reprepro.conf syntax `Pull:` is
/// the modern spelling of `Update:`; both feed the same fetch path.
/// Returns the `dists/` paths written.
pub fn run_update(
    conf_path: &Path,
    conf: &Conf,
    codename_filter: Option<&str>,
) -> Result<Vec<String>, IncludeError> {
    let root = crate::includedeb::repo_root(conf_path);
    let mut written = Vec::new();
    for upd in &conf.update_stanzas {
        written.extend(run_update_stanza(&root, conf, upd, codename_filter)?);
    }
    for pull in &conf.pull_stanzas {
        written.extend(run_update_stanza(
            &root,
            conf,
            &pull_as_update(pull),
            codename_filter,
        )?);
    }
    Ok(written)
}

/// `Pull` and `Update` stanzas share the same field set; pull is the
/// modern conf spelling of the same fetch mechanism.
fn pull_as_update(p: &Pull) -> Update {
    Update {
        name: p.name.clone(),
        method: p.method.clone(),
        uris: p.uris.clone(),
        suites: p.suites.clone(),
        components: p.components.clone(),
        architectures: p.architectures.clone(),
        extra: p.extra.clone(),
    }
}

fn run_update_stanza(
    root: &Path,
    conf: &Conf,
    upd: &Update,
    codename_filter: Option<&str>,
) -> Result<Vec<String>, IncludeError> {
    let mut written = Vec::new();
    let suites = if upd.suites.is_empty() {
        vec![conf.codename.clone()]
    } else {
        upd.suites.clone()
    };
    let components: Vec<String> = if upd.components.is_empty() {
        conf.components.clone()
    } else {
        upd.components.clone()
    };
    let architectures: Vec<String> = if upd.architectures.is_empty() {
        conf.architectures.clone()
    } else {
        upd.architectures.clone()
    };

    for uri in &upd.uris {
        for suite in &suites {
            let base = format!("{}/dists/{suite}", uri.trim_end_matches('/'));
            let Some(release_text) = fetch_text(&base, "Release")? else {
                eprintln!("reprepro: {base}/Release not found, skipping");
                continue;
            };
            let rel = parse_fields(&release_text);
            let local_codename = rel
                .get("Codename")
                .or_else(|| rel.get("Suite"))
                .cloned()
                .unwrap_or_else(|| suite.clone());
            if let Some(filter) = codename_filter {
                if local_codename != filter {
                    continue;
                }
            }
            check_valid_until(upd, &rel)?;
            verify_release_signature(uri, &base, upd)?;
            let mut local = conf.clone();
            local.codename = local_codename.clone();
            eprintln!(
                "reprepro: updating {local_codename} from {base} ({})",
                uri.trim_end_matches('/')
            );

            let rel_components = intersect(rel.get("Components").map(|s| words(s)), &components);
            let rel_arches = intersect(rel.get("Architectures").map(|s| words(s)), &architectures);
            let hashes = parse_release_hashes(&release_text);

            let mut touched_pkgs: Vec<(String, String)> = Vec::new();
            let mut touched_src: Vec<String> = Vec::new();
            for comp in &rel_components {
                // Sources index → .dsc + upstream payloads.
                if let Some(sources) = fetch_index_text(&base, comp, "source", "Sources", &hashes)?
                {
                    fetch_sources_payloads(root, uri, &base, comp, &sources)?;
                    touched_src.push(comp.clone());
                }
                for arch in &rel_arches {
                    if arch == "all" {
                        continue;
                    }
                    if let Some(pkgs) = fetch_index_text(
                        &base,
                        comp,
                        &format!("binary-{arch}"),
                        "Packages",
                        &hashes,
                    )? {
                        let n = fetch_package_payloads(root, uri, &pkgs)?;
                        if n > 0 {
                            touched_pkgs.push((comp.clone(), arch.clone()));
                        }
                    }
                }
            }

            for (comp, arch) in &touched_pkgs {
                written.push(regenerate_packages_index(root, &local, comp, arch)?);
            }
            for comp in &touched_src {
                written.push(regenerate_sources_index_pub(root, &local, comp)?);
            }
            if !touched_pkgs.is_empty() || !touched_src.is_empty() {
                written.extend(finish_distribution(root, &local)?);
            }
        }
    }
    Ok(written)
}

fn regenerate_sources_index_pub(
    root: &Path,
    conf: &Conf,
    component: &str,
) -> Result<String, IncludeError> {
    regenerate_sources_index(root, conf, component)
}

fn words(s: &str) -> Vec<String> {
    s.split_whitespace().map(str::to_string).collect()
}

/// Intersect wanted with allowed; empty `wanted` means "all allowed".
fn intersect(wanted: Option<Vec<String>>, allowed: &[String]) -> Vec<String> {
    match wanted {
        Some(w) => allowed.iter().filter(|a| w.contains(a)).cloned().collect(),
        None => allowed.to_vec(),
    }
}

// --- remote fetching --------------------------------------------------------

fn is_remote(uri: &str) -> bool {
    uri.starts_with("http://") || uri.starts_with("https://") || uri.starts_with("ftp://")
}

/// Join a suite-relative path onto the archive root URI. Remote URIs keep
/// their scheme; local paths are joined as filesystem paths.
fn join_uri(uri: &str, rel: &str) -> String {
    if is_remote(uri) {
        format!("{}/{}", uri.trim_end_matches('/'), rel)
    } else {
        // file:// URIs and plain paths both resolve via curl/copy.
        let base = uri.trim_end_matches('/');
        if base.starts_with("file://") {
            format!("{base}/{rel}")
        } else {
            format!("file://{base}/{rel}")
        }
    }
}

/// Fetch `rel` (relative to the archive root `uri`) into `dest`.
/// Returns false when the remote file does not exist.
fn fetch_file(uri: &str, rel: &str, dest: &Path) -> Result<bool, IncludeError> {
    let url = join_uri(uri, rel);
    if let Some(p) = dest.parent() {
        fs::create_dir_all(p)
            .map_err(|e| IncludeError::Io(format!("mkdir {}: {e}", p.display())))?;
    }
    if is_remote(uri) || url.starts_with("file://") {
        let tmp = dest.with_extension("part");
        let out = Command::new("curl")
            .args(["-fsSL", "--retry", "2", "-o"])
            .arg(&tmp)
            .arg(&url)
            .output()
            .map_err(|e| IncludeError::Io(format!("cannot run curl: {e}")))?;
        if !out.status.success() {
            fs::remove_file(&tmp).ok();
            return Ok(false);
        }
        fs::rename(&tmp, dest)
            .map_err(|e| IncludeError::Io(format!("rename {}: {e}", dest.display())))?;
        Ok(true)
    } else {
        let src = Path::new(uri).join(rel);
        if !src.is_file() {
            return Ok(false);
        }
        fs::copy(&src, dest)
            .map_err(|e| IncludeError::Io(format!("copy {}: {e}", src.display())))?;
        Ok(true)
    }
}

/// Split `<uri>/dists/<suite>` into (`<uri>`, `dists/<suite>`).
fn split_dists_url(dists_url: &str) -> Result<(&str, &str), IncludeError> {
    let suite_pos = dists_url
        .rfind("/dists/")
        .ok_or_else(|| IncludeError::Io(format!("bad dists url {dists_url}")))?;
    Ok((&dists_url[..suite_pos], &dists_url[suite_pos + 1..]))
}

/// Fetch `<base>/<index>` where base already includes `dists/<suite>`.
/// For each candidate suffix (`.gz`, then plain) the by-hash copies named
/// by the remote `Release` checksum sections are tried first —
/// `<comp_rel>/by-hash/<ALGO>/<hash>` — then the plain path. Returns the
/// downloaded file plus whether it is gzip-compressed (by-hash names
/// carry no extension, so the flag cannot be derived from the filename).
fn fetch_index(
    uri_root: &str,
    dists_rel: &str,
    comp_rel: &str,
    index: &str,
    work: &Path,
    hashes: &BTreeMap<String, Vec<(String, String)>>,
) -> Result<Option<(PathBuf, bool)>, IncludeError> {
    for suffix in [".gz", ""] {
        let rel = format!("{dists_rel}/{comp_rel}/{index}{suffix}");
        let gz = !suffix.is_empty();
        // by-hash negotiation: Release-listed hashes for this file,
        // strongest algorithm first.
        if let Some(entries) = hashes.get(&format!("{comp_rel}/{index}{suffix}")) {
            let mut ranked: Vec<&(String, String)> = entries.iter().collect();
            ranked.sort_by_key(|(algo, _)| algo_rank(algo));
            for (algo, hash) in ranked {
                let bh_rel = format!("{dists_rel}/{comp_rel}/by-hash/{algo}/{hash}");
                let dest = work.join(format!("idx-{}", bh_rel.replace('/', "_")));
                if fetch_file(uri_root, &bh_rel, &dest)? {
                    return Ok(Some((dest, gz)));
                }
            }
        }
        let dest = work.join(format!("idx-{}", rel.replace('/', "_")));
        if fetch_file(uri_root, &rel, &dest)? {
            return Ok(Some((dest, gz)));
        }
    }
    Ok(None)
}

/// Preference order for by-hash algorithms (lower = preferred).
fn algo_rank(algo: &str) -> u8 {
    match algo {
        "SHA256" => 0,
        "SHA1" => 1,
        "MD5" => 2,
        "SHA512" => 3,
        _ => 4,
    }
}

/// Parse a remote `Release` file's checksum sections into
/// `path -> [(ALGO, hash)]`. Sections look like:
///
/// ```text
/// SHA256:
///  9f86d0… 12345 main/binary-amd64/Packages.gz
/// ```
fn parse_release_hashes(text: &str) -> BTreeMap<String, Vec<(String, String)>> {
    let mut out: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    let mut algo: Option<String> = None;
    for line in text.lines() {
        if line.starts_with(' ') || line.starts_with('\t') {
            if let Some(a) = &algo {
                let mut it = line.split_whitespace();
                if let (Some(hash), Some(_size), Some(path)) = (it.next(), it.next(), it.next()) {
                    out.entry(path.to_string())
                        .or_default()
                        .push((a.clone(), hash.to_string()));
                }
            }
            continue;
        }
        algo = match line.split_once(':') {
            Some((k, v))
                if v.trim().is_empty()
                    && matches!(k.trim(), "MD5Sum" | "SHA1" | "SHA256" | "SHA512") =>
            {
                Some(k.trim().to_string())
            }
            _ => None,
        };
    }
    out
}

/// Fetch an index file's *text* (decompressing `.gz` via system gzip),
/// preferring by-hash locations advertised by the remote `Release`.
fn fetch_index_text(
    dists_url: &str,
    comp: &str,
    sub: &str,
    index: &str,
    hashes: &BTreeMap<String, Vec<(String, String)>>,
) -> Result<Option<String>, IncludeError> {
    let (uri_root, dists_rel) = split_dists_url(dists_url)?;
    let comp_rel = format!("{comp}/{sub}");
    let work = std::env::temp_dir().join(format!("sigmaos-reprepro-{}", std::process::id()));
    fs::create_dir_all(&work)
        .map_err(|e| IncludeError::Io(format!("mkdir {}: {e}", work.display())))?;
    let Some((path, gz)) = fetch_index(uri_root, dists_rel, &comp_rel, index, &work, hashes)?
    else {
        return Ok(None);
    };
    let text = if gz {
        let out = Command::new("gzip")
            .arg("-dc")
            .arg(&path)
            .output()
            .map_err(|e| IncludeError::Io(format!("cannot run gzip: {e}")))?;
        if !out.status.success() {
            return Err(IncludeError::Io(format!(
                "gunzip {} failed: {}",
                path.display(),
                String::from_utf8_lossy(&out.stderr)
            )));
        }
        String::from_utf8_lossy(&out.stdout).to_string()
    } else {
        fs::read_to_string(&path)
            .map_err(|e| IncludeError::Io(format!("read {}: {e}", path.display())))?
    };
    Ok(Some(text))
}

/// Fetch the remote `Release`/`Release.gz` text under `<base>` (already a
/// full `<uri>/dists/<suite>` URL).
fn fetch_text(dists_url: &str, name: &str) -> Result<Option<String>, IncludeError> {
    let (uri_root, dists_rel) = split_dists_url(dists_url)?;
    let work = std::env::temp_dir().join(format!("sigmaos-reprepro-{}", std::process::id()));
    fs::create_dir_all(&work)
        .map_err(|e| IncludeError::Io(format!("mkdir {}: {e}", work.display())))?;
    let rel = format!("{dists_rel}/{name}");
    for suffix in [".gz", ""] {
        let rel_gz = format!("{rel}{suffix}");
        let d = work.join(format!("rel-{name}{suffix}"));
        if fetch_file(uri_root, &rel_gz, &d)? {
            let text = if suffix == ".gz" {
                let out = Command::new("gzip")
                    .arg("-dc")
                    .arg(&d)
                    .output()
                    .map_err(|e| IncludeError::Io(format!("cannot run gzip: {e}")))?;
                if !out.status.success() {
                    return Err(IncludeError::Io("gunzip Release failed".to_string()));
                }
                String::from_utf8_lossy(&out.stdout).to_string()
            } else {
                fs::read_to_string(&d)
                    .map_err(|e| IncludeError::Io(format!("read {}: {e}", d.display())))?
            };
            return Ok(Some(text));
        }
    }
    Ok(None)
}

// --- Release signature & validity checks ------------------------------------

/// How a failed/unavailable signature verification is treated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SigVerdict {
    /// Signature verified.
    Good,
    /// Verification ran but the signature is bad.
    Bad,
    /// No signature artifact, or gpg could not check it (no key, etc.).
    Unverifiable,
}

/// `VerifyRelease:` stanza field → enforcement level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VerifyLevel {
    /// `yes`, `succeed`: any problem is fatal.
    Required,
    /// `unless-positive`: bad signature is fatal, unverifiable is a warning.
    Lenient,
    /// `ifpossible`: every failure is a warning.
    Warn,
    /// `no` or unset: skip verification.
    Off,
}

fn verify_level(upd: &Update) -> VerifyLevel {
    match upd
        .extra
        .get("VerifyRelease")
        .map(|s| s.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("yes") | Some("succeed") => VerifyLevel::Required,
        Some("unless-positive") => VerifyLevel::Lenient,
        Some("ifpossible") => VerifyLevel::Warn,
        _ => VerifyLevel::Off,
    }
}

/// Enforce `VerifyRelease:` for the suite at `dists_url`. Fetches
/// `InRelease` (clearsigned) or `Release.gpg`+`Release` (detached) and
/// runs `gpg --batch --verify` against the ambient keyring (`GNUPGHOME`
/// honored by gpg itself).
fn verify_release_signature(_uri: &str, dists_url: &str, upd: &Update) -> Result<(), IncludeError> {
    let level = verify_level(upd);
    if level == VerifyLevel::Off {
        return Ok(());
    }
    let (uri_root, dists_rel) = split_dists_url(dists_url)?;
    let work = std::env::temp_dir().join(format!("sigmaos-reprepro-verify-{}", std::process::id()));
    fs::create_dir_all(&work)
        .map_err(|e| IncludeError::Io(format!("mkdir {}: {e}", work.display())))?;

    // Prefer InRelease (clearsigned); fall back to detached Release.gpg.
    let inrelease = work.join("InRelease");
    let mut artifact: Option<(PathBuf, Option<PathBuf>)> = None;
    if fetch_file(uri_root, &format!("{dists_rel}/InRelease"), &inrelease)? {
        artifact = Some((inrelease.clone(), None));
    } else {
        let sig = work.join("Release.gpg");
        let rel = work.join("Release");
        if fetch_file(uri_root, &format!("{dists_rel}/Release.gpg"), &sig)?
            && fetch_file(uri_root, &format!("{dists_rel}/Release"), &rel)?
        {
            artifact = Some((sig, Some(rel)));
        }
    }
    let Some((sig_or_clear, data)) = artifact else {
        return apply_verdict(
            SigVerdict::Unverifiable,
            "no InRelease or Release.gpg published",
            level,
        );
    };

    let mut cmd = Command::new("gpg");
    cmd.arg("--batch").arg("--verify");
    if let Some(d) = &data {
        cmd.arg(sig_or_clear).arg(d);
    } else {
        cmd.arg(&sig_or_clear);
    }
    let out = cmd
        .output()
        .map_err(|e| IncludeError::Io(format!("cannot run gpg: {e}")))?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let v = if out.status.success() {
        SigVerdict::Good
    } else if text.contains("BAD signature") || text.contains("BADSIG") {
        SigVerdict::Bad
    } else {
        SigVerdict::Unverifiable
    };
    apply_verdict(
        v,
        &format!("gpg --verify: {}", text.lines().last().unwrap_or("")),
        level,
    )
}

/// Map a signature verdict onto the configured `VerifyRelease` level.
fn apply_verdict(v: SigVerdict, detail: &str, level: VerifyLevel) -> Result<(), IncludeError> {
    match (v, level) {
        (SigVerdict::Good, _) => Ok(()),
        (SigVerdict::Bad, VerifyLevel::Required | VerifyLevel::Lenient) => Err(IncludeError::Io(
            format!("Release signature verification failed: {detail}"),
        )),
        (SigVerdict::Bad, _) => {
            eprintln!("reprepro: warning: {detail}");
            Ok(())
        }
        (SigVerdict::Unverifiable, VerifyLevel::Required) => Err(IncludeError::Io(format!(
            "VerifyRelease required but verification impossible: {detail}"
        ))),
        (SigVerdict::Unverifiable, _) => {
            eprintln!("reprepro: warning: Release not verified ({detail})");
            Ok(())
        }
    }
}

/// Enforce `CheckValidUntil:` — `yes` fails on an expired or missing
/// `Valid-Until:` field, `ifpossible` warns, anything else skips.
fn check_valid_until(upd: &Update, rel: &BTreeMap<String, String>) -> Result<(), IncludeError> {
    let setting = upd
        .extra
        .get("CheckValidUntil")
        .map(|s| s.trim().to_ascii_lowercase());
    let hard = match setting.as_deref() {
        Some("yes") => true,
        Some("ifpossible") | Some("if-possible") => false,
        _ => return Ok(()),
    };
    let Some(valid_until) = rel.get("Valid-Until") else {
        if hard {
            return Err(IncludeError::Io(
                "CheckValidUntil: Release has no Valid-Until field".to_string(),
            ));
        }
        eprintln!("reprepro: warning: Release has no Valid-Until field");
        return Ok(());
    };
    let now = unix_now()?;
    match parse_date_epoch(valid_until) {
        Some(expiry) if expiry < now => {
            if hard {
                Err(IncludeError::Io(format!(
                    "Release Valid-Until {valid_until} has passed"
                )))
            } else {
                eprintln!("reprepro: warning: Release Valid-Until {valid_until} has passed");
                Ok(())
            }
        }
        Some(_) => Ok(()),
        None => {
            if hard {
                Err(IncludeError::Io(format!(
                    "CheckValidUntil: cannot parse Valid-Until {valid_until:?}"
                )))
            } else {
                eprintln!("reprepro: warning: cannot parse Valid-Until {valid_until:?}");
                Ok(())
            }
        }
    }
}

fn unix_now() -> Result<i64, IncludeError> {
    let out = Command::new("date")
        .args(["+%s"])
        .output()
        .map_err(|e| IncludeError::Io(format!("cannot run date: {e}")))?;
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .map_err(|e| IncludeError::Io(format!("cannot parse date +%s: {e}")))
}

/// Parse an RFC-2822-ish date (`Tue, 23 Dec 2025 12:00:00 UTC`) to
/// epoch seconds via the system `date` tool.
fn parse_date_epoch(s: &str) -> Option<i64> {
    let out = Command::new("date")
        .args(["-u", "-d", s, "+%s"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

// --- index parsing ----------------------------------------------------------

/// Parse deb822-ish `Key: value` fields from the first stanza of `text`.
fn parse_fields(text: &str) -> std::collections::BTreeMap<String, String> {
    let mut map = std::collections::BTreeMap::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            map.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    map
}

/// Collect `Filename:` values from a Packages index text.
fn index_filenames(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| l.strip_prefix("Filename: ").map(str::to_string))
        .collect()
}

/// Download every `Filename:` payload of a Packages index into the pool.
/// Returns the number of files fetched.
fn fetch_package_payloads(root: &Path, uri: &str, pkgs: &str) -> Result<usize, IncludeError> {
    let mut n = 0;
    let mut seen = BTreeSet::new();
    for filename in index_filenames(pkgs) {
        if !seen.insert(filename.clone()) {
            continue;
        }
        let dest = root.join(&filename);
        if dest.is_file() {
            continue;
        }
        if fetch_file(uri, &filename, &dest)? {
            n += 1;
        } else {
            eprintln!("reprepro: pool file not found: {filename}");
        }
    }
    Ok(n)
}

/// Download `.dsc` + `Files:`-listed payloads for every stanza of a
/// Sources index text.
fn fetch_sources_payloads(
    root: &Path,
    uri: &str,
    _dists_url: &str,
    _comp: &str,
    sources: &str,
) -> Result<(), IncludeError> {
    for stanza in sources.split("\n\n") {
        let fields = parse_stanza_fields(stanza);
        let Some(directory) = fields.get("Directory").cloned() else {
            continue;
        };
        let source = fields.get("Source").or_else(|| fields.get("Package"));
        let version = fields.get("Version");
        // Files: continuation entries: "<md5> <size> <name>".
        for (md5, _size, name) in parse_files_field(stanza) {
            let rel = format!("{directory}/{name}");
            let dest = root.join(&rel);
            if !dest.is_file() && fetch_file(uri, &rel, &dest)? {
                let _ = md5;
            }
        }
        // The .dsc itself is not listed in Files:; locate it by name.
        if let (Some(src), Some(ver)) = (source, version) {
            for cand in dsc_candidates(src, ver) {
                let rel = format!("{directory}/{cand}");
                let dest = root.join(&rel);
                if dest.is_file() {
                    break;
                }
                if fetch_file(uri, &rel, &dest)? {
                    break;
                }
            }
        }
    }
    Ok(())
}

/// Parse a full deb822 stanza (including continuation lines) into a
/// field map; `Files:` accumulates its continuation entries.
fn parse_stanza_fields(stanza: &str) -> std::collections::BTreeMap<String, String> {
    let mut map = std::collections::BTreeMap::new();
    let mut last_key = String::new();
    for line in stanza.lines() {
        if line.starts_with(' ') || line.starts_with('\t') {
            if last_key == "Files" {
                let cur: &mut String = map.entry("Files".to_string()).or_default();
                cur.push('\n');
                cur.push_str(line.trim());
            }
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            let k = k.trim().to_string();
            map.insert(k.clone(), v.trim().to_string());
            last_key = k;
        }
    }
    map
}

/// Extract `(md5, size, name)` triples from a stanza's `Files:` field.
fn parse_files_field(stanza: &str) -> Vec<(String, u64, String)> {
    let mut out = Vec::new();
    let mut in_files = false;
    for line in stanza.lines() {
        if !line.starts_with(' ') && !line.starts_with('\t') {
            in_files = line.starts_with("Files:");
            continue;
        }
        if !in_files {
            continue;
        }
        let t = line.trim();
        let mut it = t.split_whitespace();
        let (Some(md5), Some(size), Some(name)) = (it.next(), it.next(), it.next()) else {
            continue;
        };
        out.push((md5.to_string(), size.parse().unwrap_or(0), name.to_string()));
    }
    out
}

/// Candidate `.dsc` filenames for a source/version pair.
fn dsc_candidates(source: &str, version: &str) -> Vec<String> {
    let no_epoch = version.split_once(':').map(|(_, r)| r).unwrap_or(version);
    let mut v = vec![
        format!("{source}_{version}.dsc"),
        format!("{source}_{no_epoch}.dsc"),
    ];
    v.dedup();
    v
}
