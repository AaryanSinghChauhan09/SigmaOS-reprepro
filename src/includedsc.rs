// SPDX-License-Identifier: GPL-3.0-or-later
//! `includedsc` support: copy a `.dsc` plus its referenced upstream
//! files into `pool/` and regenerate the per-component `Sources`
//! indices under `dists/`.
//!
//! Scope notes vs. upstream reprepro:
//! - Component selection matches `includedeb`: `-C` wins, else a
//!   single-component conf; override-file section guessing is not
//!   implemented.
//! - Pool layout reuses the flat `pool/<component>/<prefix>/<source>/`
//!   directory (same simplification as `includedeb`); the `Directory:`
//!   field in each `Sources` stanza points there.
//! - The `Files:` stanza is taken verbatim from the `.dsc` (md5+size+
//!   name); each listed file's md5 is verified against the `.dsc`
//!   before copying. `Checksums-Sha256:`-only `.dsc`s are accepted via
//!   the same field parser.

use std::fs;
use std::path::{Path, PathBuf};

use crate::includedeb::{
    finish_distribution, version_cmp, write_index_byhash, IncludeError, IncludeOpts,
};
use crate::{pool_path, Conf};

/// Parsed first stanza of a `.dsc` file.
pub(crate) struct DscControl {
    /// Raw stanza text (trimmed) — becomes the Sources stanza body.
    pub(crate) stanza: String,
    /// `Source:` field (falls back to `Package:`).
    pub(crate) source: String,
    pub(crate) version: String,
    /// `(md5, size, filename)` entries from `Files:`.
    pub(crate) files: Vec<(String, u64, String)>,
}

/// Split the first deb822 stanza of `text` into (header lines).
fn first_stanza(text: &str) -> String {
    let mut out = String::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            break;
        }
        out.push_str(line);
        out.push('\n');
    }
    out.trim_end().to_string()
}

/// Extract a single-line deb822 field value from a stanza.
fn field(stanza: &str, name: &str) -> Option<String> {
    for line in stanza.lines() {
        if let Some(rest) = line.strip_prefix(name) {
            if let Some(v) = rest.strip_prefix(':') {
                let v = v.trim();
                if !v.is_empty() {
                    return Some(v.to_string());
                }
            }
        }
    }
    None
}

/// Parse `Files:` (and `Checksums-Sha256:` fallback) entries:
/// continuation lines of the form ` <sum> <size> <name>`.
fn parse_file_list(stanza: &str, field_name: &str) -> Vec<(String, u64, String)> {
    let mut out = Vec::new();
    let mut in_field = false;
    for line in stanza.lines() {
        if line.starts_with(' ') || line.starts_with('\t') {
            if in_field {
                let parts: Vec<&str> = line.split_whitespace().collect();
                if parts.len() >= 3 {
                    if let Ok(size) = parts[1].parse::<u64>() {
                        out.push((parts[0].to_string(), size, parts[2..].join(" ")));
                    }
                }
            }
            continue;
        }
        in_field = line.starts_with(field_name);
    }
    out
}

/// Read and parse a `.dsc` file.
pub(crate) fn dsc_control(path: &Path) -> Result<DscControl, IncludeError> {
    let text = fs::read_to_string(path)
        .map_err(|e| IncludeError::Io(format!("read {}: {e}", path.display())))?;
    let stanza = first_stanza(&text);
    if stanza.is_empty() {
        return Err(IncludeError::Control(format!(
            "{}: empty or unreadable stanza",
            path.display()
        )));
    }
    let source = field(&stanza, "Source")
        .or_else(|| field(&stanza, "Package"))
        .ok_or_else(|| {
            IncludeError::Control(format!("{}: no Source/Package field", path.display()))
        })?;
    let version = field(&stanza, "Version")
        .ok_or_else(|| IncludeError::Control(format!("{}: no Version field", path.display())))?;
    let mut files = parse_file_list(&stanza, "Files:");
    if files.is_empty() {
        files = parse_file_list(&stanza, "Checksums-Sha256:");
    }
    Ok(DscControl {
        stanza,
        source,
        version,
        files,
    })
}

/// md5 digest of a file via coreutils `md5sum`.
pub(crate) fn md5_file(path: &Path) -> Result<String, IncludeError> {
    let out = std::process::Command::new("md5sum")
        .arg(path)
        .output()
        .map_err(|e| IncludeError::Io(format!("cannot run md5sum: {e}")))?;
    if !out.status.success() {
        return Err(IncludeError::Io(format!(
            "md5sum failed on {}",
            path.display()
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_string())
}

/// Copy `dscs` plus their referenced files into `pool/` and regenerate
/// the `Sources` indices. Returns the `dists/` paths written.
pub fn include_dscs(
    conf_path: &Path,
    conf: &Conf,
    dscs: &[PathBuf],
    opts: &IncludeOpts,
) -> Result<Vec<String>, IncludeError> {
    if conf.codename.is_empty() {
        return Err(IncludeError::Control(
            "conf has no Codename; cannot place packages".to_string(),
        ));
    }
    let root = crate::includedeb::repo_root(conf_path);
    let mut touched: Vec<String> = Vec::new(); // components

    for dsc in dscs {
        let ctl = dsc_control(dsc)?;
        let component = match &opts.component {
            Some(c) => c.clone(),
            None if conf.components.len() == 1 => conf.components[0].clone(),
            None => {
                return Err(IncludeError::NoComponent(format!(
                    "{} ({})",
                    ctl.source, ctl.version
                )))
            }
        };
        if !conf.components.iter().any(|c| c == &component) {
            return Err(IncludeError::Control(format!(
                "component {component:?} not in conf Components"
            )));
        }

        let dsc_dir = dsc.parent().unwrap_or_else(|| Path::new("."));
        // The .dsc itself goes into the pool alongside its payload files.
        let dsc_name = dsc
            .file_name()
            .ok_or_else(|| IncludeError::Deb(format!("{}: no filename", dsc.display())))?
            .to_string_lossy()
            .to_string();
        copy_into_pool(&root, &component, &ctl.source, dsc, &dsc_name)?;

        for (sum, _size, name) in &ctl.files {
            // `Files:` entries may carry a leading `./`.
            let rel = name.strip_prefix("./").unwrap_or(name);
            let src = dsc_dir.join(rel);
            if !src.is_file() {
                return Err(IncludeError::Deb(format!(
                    "{}: listed file {} not found",
                    dsc.display(),
                    src.display()
                )));
            }
            // `Files:` md5 is authoritative when present; sha256-only
            // fallbacks skip verification (no md5 to compare).
            if sum.len() == 32 && md5_file(&src)? != *sum {
                return Err(IncludeError::Deb(format!(
                    "{}: md5 mismatch for {}",
                    dsc.display(),
                    rel
                )));
            }
            copy_into_pool(&root, &component, &ctl.source, &src, rel)?;
        }

        if !touched.contains(&component) {
            touched.push(component);
        }
    }

    let mut written = Vec::new();
    for component in &touched {
        written.push(regenerate_sources_index(&root, conf, component)?);
    }
    written.extend(finish_distribution(&root, conf)?);
    Ok(written)
}

/// Copy `src` to `pool/<component>/<prefix>/<source>/<name>`.
pub(crate) fn copy_into_pool(
    root: &Path,
    component: &str,
    source: &str,
    src: &Path,
    name: &str,
) -> Result<(), IncludeError> {
    let rel = pool_path(component, source, name);
    let dest = root.join(&rel);
    if let Some(p) = dest.parent() {
        fs::create_dir_all(p)
            .map_err(|e| IncludeError::Io(format!("mkdir {}: {e}", p.display())))?;
    }
    fs::copy(src, &dest)
        .map_err(|e| IncludeError::Io(format!("copy {} -> {}: {e}", src.display(), dest.display())))
        .map(|_| ())
}

/// Regenerate `dists/<codename>/<component>/source/Sources[.gz]` from
/// every `.dsc` under `pool/<component>/`.
fn regenerate_sources_index(
    root: &Path,
    conf: &Conf,
    component: &str,
) -> Result<String, IncludeError> {
    let pool_dir = root.join("pool").join(component);
    let mut dscs = Vec::new();
    collect_dscs(&pool_dir, &mut dscs)?;

    let mut entries: Vec<(String, String, String)> = Vec::new(); // (source, version, stanza)
    for p in dscs {
        let ctl = dsc_control(&p)?;
        let dir = format!(
            "pool/{}/{}/{}",
            component,
            crate::pool_prefix(&ctl.source),
            ctl.source
        );
        let stanza = format!("{}\nDirectory: {}\n", ctl.stanza, dir);
        entries.push((ctl.source, ctl.version, stanza));
    }
    entries.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| version_cmp(&a.1, &b.1))
            .then_with(|| a.2.cmp(&b.2))
    });

    let mut text = String::new();
    for (_src, _ver, stanza) in &entries {
        text.push_str(stanza);
        text.push('\n');
    }

    let dir = root
        .join("dists")
        .join(&conf.codename)
        .join(component)
        .join("source");
    fs::create_dir_all(&dir)
        .map_err(|e| IncludeError::Io(format!("mkdir {}: {e}", dir.display())))?;
    let plain = dir.join("Sources");
    fs::write(&plain, &text)
        .map_err(|e| IncludeError::Io(format!("write {}: {e}", plain.display())))?;
    let gz = dir.join("Sources.gz");
    let file = fs::File::create(&gz)
        .map_err(|e| IncludeError::Io(format!("create {}: {e}", gz.display())))?;
    let status = std::process::Command::new("gzip")
        .arg("-n")
        .arg("-c")
        .arg(&plain)
        .stdout(file)
        .status()
        .map_err(|e| IncludeError::Io(format!("cannot run gzip: {e}")))?;
    if !status.success() {
        return Err(IncludeError::Io("gzip failed".to_string()));
    }
    write_index_byhash(&dir)?;
    Ok(format!(
        "dists/{}/{}/source/Sources",
        conf.codename, component
    ))
}

/// Depth-first walk collecting `*.dsc` files under `dir`.
fn collect_dscs(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), IncludeError> {
    if !dir.is_dir() {
        return Ok(());
    }
    let mut entries = fs::read_dir(dir)
        .map_err(|e| IncludeError::Io(format!("read_dir {}: {e}", dir.display())))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| IncludeError::Io(e.to_string()))?;
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let p = e.path();
        if p.is_dir() {
            collect_dscs(&p, out)?;
        } else if p
            .file_name()
            .is_some_and(|n| n.to_string_lossy().ends_with(".dsc"))
        {
            out.push(p);
        }
    }
    Ok(())
}

/// `includechanges CODEBIENAME CHANGES...`: copy each `.changes` file
/// and every payload its `Files:` stanza references into `pool/`, then
/// regenerate the affected `Packages`/`Sources` indices and the
/// `Release` tail. Returns the `dists/` paths written.
pub fn include_changes(
    conf_path: &Path,
    conf: &Conf,
    changes: &[PathBuf],
    opts: &IncludeOpts,
) -> Result<Vec<String>, IncludeError> {
    if conf.codename.is_empty() {
        return Err(IncludeError::Control(
            "conf has no Codename; cannot place packages".to_string(),
        ));
    }
    let root = crate::includedeb::repo_root(conf_path);
    let mut touched: Vec<String> = Vec::new();

    for ch in changes {
        // .changes shares the .dsc deb822 shape (Source/Version/Files:).
        let ctl = dsc_control(ch)?;
        let component = match &opts.component {
            Some(c) => c.clone(),
            None if conf.components.len() == 1 => conf.components[0].clone(),
            None => {
                return Err(IncludeError::NoComponent(format!(
                    "{} ({})",
                    ctl.source, ctl.version
                )))
            }
        };
        if !conf.components.iter().any(|c| c == &component) {
            return Err(IncludeError::Control(format!(
                "component {component:?} not in conf Components"
            )));
        }

        let ch_dir = ch.parent().unwrap_or_else(|| Path::new("."));
        let ch_name = ch
            .file_name()
            .ok_or_else(|| IncludeError::Deb(format!("{}: no filename", ch.display())))?
            .to_string_lossy()
            .to_string();
        copy_into_pool(&root, &component, &ctl.source, ch, &ch_name)?;

        for (sum, _size, name) in &ctl.files {
            let rel = name.strip_prefix("./").unwrap_or(name);
            let src = ch_dir.join(rel);
            if !src.is_file() {
                return Err(IncludeError::Deb(format!(
                    "{}: listed file {} not found",
                    ch.display(),
                    src.display()
                )));
            }
            if sum.len() == 32 && md5_file(&src)? != *sum {
                return Err(IncludeError::Deb(format!(
                    "{}: md5 mismatch for {}",
                    ch.display(),
                    rel
                )));
            }
            copy_into_pool(&root, &component, &ctl.source, &src, rel)?;
        }

        if !touched.contains(&component) {
            touched.push(component);
        }
    }

    let mut written = Vec::new();
    for component in &touched {
        // Indices are rebuilt wholesale from the whole pool, so
        // regenerate every served arch + the source index.
        for arch in &conf.architectures {
            if arch == "all" {
                continue;
            }
            written.push(crate::includedeb::regenerate_packages_index(
                &root, conf, component, arch,
            )?);
            if let Some(p) =
                crate::includedeb::maybe_regenerate_contents(&root, conf, component, arch)?
            {
                written.push(p);
            }
        }
        written.push(regenerate_sources_index(&root, conf, component)?);
    }
    written.extend(finish_distribution(&root, conf)?);
    Ok(written)
}
