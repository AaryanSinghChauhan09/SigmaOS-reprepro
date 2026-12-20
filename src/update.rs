// SPDX-License-Identifier: GPL-3.0-or-later
//! `update` support: fetch remote `dists/` indices and `pool/` payloads
//! declared by `[Update]` conf stanzas, then regenerate local indices.
//!
//! Scope notes vs. upstream reprepro:
//! - Fetch methods: `http`/`https`/`ftp` via `curl`; `file`/`copy`/local
//!   paths via filesystem copy or `file://` curl. No rsync, no tor.
//! - Release verification is structural only: the remote `Release` (or
//!   `Release.gz`) must parse and its `Codename:`/`Suite:`/`Components:`/
//!   `Architectures:` fields are honored. `VerifyRelease: yes` GPG
//!   checking is not implemented — the overlay publishes unsigned or
//!   self-signed repos where this is acceptable; treat fetched content
//!   as trusted transport data.
//! - Index files are fetched by their plain names (`Packages.gz`,
//!   `Sources.gz`); by-hash negotiation is not implemented.
//! - `.dsc` payloads are located by `<source>_<version>.dsc` candidate
//!   names (epoch-stripped and raw variants); upstream tarballs and
//!   other `Files:`-listed payloads come from the `Sources` stanza.
//! - Pool files already present are skipped (no hash comparison).

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::includedeb::{finish_distribution, regenerate_packages_index, IncludeError};
use crate::includedsc::regenerate_sources_index;
use crate::{Conf, Update};

/// Run `reprepro update [CODEBIENAME]`: apply every matching `[Update]`
/// stanza (or only those whose fetched `Codename:` matches the filter).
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
    Ok(written)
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
            let mut local = conf.clone();
            local.codename = local_codename.clone();
            eprintln!(
                "reprepro: updating {local_codename} from {base} ({})",
                uri.trim_end_matches('/')
            );

            let rel_components = intersect(rel.get("Components").map(|s| words(s)), &components);
            let rel_arches = intersect(rel.get("Architectures").map(|s| words(s)), &architectures);

            let mut touched_pkgs: Vec<(String, String)> = Vec::new();
            let mut touched_src: Vec<String> = Vec::new();
            for comp in &rel_components {
                // Sources index → .dsc + upstream payloads.
                if let Some(sources) = fetch_index_text(&base, comp, "source", "Sources")? {
                    fetch_sources_payloads(root, uri, &base, comp, &sources)?;
                    touched_src.push(comp.clone());
                }
                for arch in &rel_arches {
                    if arch == "all" {
                        continue;
                    }
                    if let Some(pkgs) =
                        fetch_index_text(&base, comp, &format!("binary-{arch}"), "Packages")?
                    {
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

/// Fetch `<base>/<index>` where base already includes `dists/<suite>`;
/// tries `<index>.gz` then `<index>`.
fn fetch_index(
    uri_root: &str,
    dists_rel: &str,
    comp_rel: &str,
    index: &str,
    work: &Path,
) -> Result<Option<PathBuf>, IncludeError> {
    for suffix in [".gz", ""] {
        let rel = format!("{dists_rel}/{comp_rel}/{index}{suffix}");
        let dest = work.join(format!("idx-{}", rel.replace('/', "_")));
        if fetch_file(uri_root, &rel, &dest)? {
            return Ok(Some(dest));
        }
    }
    Ok(None)
}

/// Fetch an index file's *text* (decompressing `.gz` via system gzip).
fn fetch_index_text(
    dists_url: &str,
    comp: &str,
    sub: &str,
    index: &str,
) -> Result<Option<String>, IncludeError> {
    // dists_url is `<uri>/dists/<suite>` — recover the archive root.
    let suite_pos = dists_url
        .rfind("/dists/")
        .ok_or_else(|| IncludeError::Io(format!("bad dists url {dists_url}")))?;
    let uri_root = &dists_url[..suite_pos];
    let dists_rel = &dists_url[suite_pos + 1..]; // dists/<suite>
    let comp_rel = format!("{comp}/{sub}");
    let work = std::env::temp_dir().join(format!("sigmaos-reprepro-{}", std::process::id()));
    fs::create_dir_all(&work)
        .map_err(|e| IncludeError::Io(format!("mkdir {}: {e}", work.display())))?;
    let Some(path) = fetch_index(uri_root, dists_rel, &comp_rel, index, &work)? else {
        return Ok(None);
    };
    let text = if path.extension().is_some_and(|e| e == "gz") {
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
    let suite_pos = dists_url
        .rfind("/dists/")
        .ok_or_else(|| IncludeError::Io(format!("bad dists url {dists_url}")))?;
    let uri_root = &dists_url[..suite_pos];
    let dists_rel = &dists_url[suite_pos + 1..];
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
