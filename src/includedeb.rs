// SPDX-License-Identifier: GPL-3.0-or-later
//! `includedeb` support: copy `.deb` files into `pool/` and regenerate
//! the per-architecture `Packages` indices under `dists/`.
//!
//! Scope notes vs. upstream reprepro:
//! - Component selection: `-C/--component` wins; with a single configured
//!   component it is used automatically; otherwise `conf/override`
//!   `Package:`/`Source:` → `Component:` stanzas are consulted before
//!   failing with a `-C` hint.
//! - Index regeneration covers `Packages`/`Packages.gz` plus an unsigned
//!   `dists/<codename>/Release` with `MD5Sum`/`SHA1`/`SHA256` sections
//!   (verified consumable by `apt-get update`/`install` on `trusted=yes`
//!   sources). `InRelease`/`Release.gpg` signing, by-hash copies,
//!   `Contents`, and pdiffs remain external steps.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{pool_path, Conf};

/// Errors raised by `includedeb`.
#[derive(Debug)]
pub enum IncludeError {
    /// A `.deb` could not be read or its control data extracted.
    Deb(String),
    /// Control data lacked a required field.
    Control(String),
    /// No component could be determined for the package.
    NoComponent(String),
    /// The deb's architecture is not served by this distribution.
    BadArchitecture(String),
    /// Filesystem or subprocess failure.
    Io(String),
}

impl std::fmt::Display for IncludeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Deb(s) => write!(f, "invalid deb: {s}"),
            Self::Control(s) => write!(f, "bad control data: {s}"),
            Self::NoComponent(s) => write!(f, "cannot guess component for {s}: use -C"),
            Self::BadArchitecture(s) => write!(f, "architecture not served: {s}"),
            Self::Io(s) => write!(f, "{s}"),
        }
    }
}

impl std::error::Error for IncludeError {}

/// Options for [`include_debs`].
#[derive(Debug, Default, Clone)]
pub struct IncludeOpts {
    /// `-C`: force the component (otherwise single-component conf or error).
    pub component: Option<String>,
    /// `-A`: restrict the command to one architecture.
    pub arch: Option<String>,
}

/// Parsed control stanza of a `.deb` (raw text preserved for re-emit).
struct DebControl {
    /// `dpkg-deb -f` output, trimmed — becomes the Packages stanza body.
    stanza: String,
    package: String,
    version: String,
    architecture: String,
    /// `Source:` first token, or the package name when absent.
    source_name: String,
    section: String,
}

/// Extract the control stanza via `dpkg-deb -f`.
fn deb_control(deb: &Path) -> Result<DebControl, IncludeError> {
    let out = Command::new("dpkg-deb")
        .arg("-f")
        .arg(deb)
        .output()
        .map_err(|e| IncludeError::Io(format!("cannot run dpkg-deb: {e}")))?;
    if !out.status.success() {
        return Err(IncludeError::Deb(format!(
            "{}: {}",
            deb.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let mut fields = BTreeMap::new();
    let mut cur: Option<String> = None;
    for line in text.lines() {
        if line.starts_with(' ') || line.starts_with('\t') {
            if let Some(k) = &cur {
                let prev = fields.get(k).cloned().unwrap_or_default();
                fields.insert(k.clone(), format!("{prev}\n{line}"));
            }
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            cur = Some(k.trim().to_string());
            fields.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    let get = |k: &str| fields.get(k).cloned().unwrap_or_default();
    let package = get("Package");
    let version = get("Version");
    let architecture = get("Architecture");
    if package.is_empty() || version.is_empty() || architecture.is_empty() {
        return Err(IncludeError::Control(format!(
            "{}: missing Package/Version/Architecture",
            deb.display()
        )));
    }
    let source_first = get("Source")
        .split(|c: char| c.is_whitespace() || c == '(')
        .next()
        .unwrap_or("")
        .to_string();
    Ok(DebControl {
        stanza: text.trim_end().to_string(),
        source_name: if source_first.is_empty() {
            package.clone()
        } else {
            source_first
        },
        package,
        version,
        architecture,
        section: get("Section"),
    })
}

/// `md5sum`/`sha1sum`/`sha256sum` digest of a file via coreutils.
fn file_sum(algo: &str, path: &Path) -> Result<String, IncludeError> {
    let out = Command::new(algo)
        .arg(path)
        .output()
        .map_err(|e| IncludeError::Io(format!("cannot run {algo}: {e}")))?;
    if !out.status.success() {
        return Err(IncludeError::Io(format!(
            "{algo} failed on {}",
            path.display()
        )));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    Ok(text.split_whitespace().next().unwrap_or("").to_string())
}

/// dpkg version ordering (`dpkg --compare-versions` semantics).
pub(crate) fn version_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let (ea, ra) = split_epoch(a);
    let (eb, rb) = split_epoch(b);
    ea.cmp(&eb).then_with(|| vercmp(ra, rb))
}

fn split_epoch(v: &str) -> (u64, &str) {
    match v.split_once(':') {
        Some((e, r)) => (e.parse().unwrap_or(0), r),
        None => (0, v),
    }
}

/// Upstream[-revision] comparison: last `-` separates the revision.
fn vercmp(a: &str, b: &str) -> std::cmp::Ordering {
    let (au, ar) = split_rev(a);
    let (bu, br) = split_rev(b);
    upstream_cmp(au, bu).then_with(|| upstream_cmp(ar, br))
}

fn split_rev(v: &str) -> (&str, &str) {
    match v.rfind('-') {
        Some(i) => (&v[..i], &v[i + 1..]),
        None => (v, ""),
    }
}

fn upstream_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering::*;
    let mut ai = a.chars().peekable();
    let mut bi = b.chars().peekable();
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return Equal,
            // '~' sorts before everything, including end-of-string.
            (None, Some('~')) => return Greater,
            (Some('~'), None) => return Less,
            (None, Some(_)) => return Less,
            (Some(_), None) => return Greater,
            (Some('~'), Some(c)) if c != '~' => {
                // '~' sorts before everything except another '~'.
                ai.next();
                bi.next();
                return Less;
            }
            (Some(ca), Some(cb)) => {
                ai.next();
                bi.next();
                if ca.is_ascii_digit() && cb.is_ascii_digit() {
                    let mut na = String::from(ca);
                    let mut nb = String::from(cb);
                    while ai.peek().is_some_and(|c| c.is_ascii_digit()) {
                        na.push(ai.next().unwrap());
                    }
                    while bi.peek().is_some_and(|c| c.is_ascii_digit()) {
                        nb.push(bi.next().unwrap());
                    }
                    let na = na.trim_start_matches('0');
                    let nb = nb.trim_start_matches('0');
                    let ord = na.len().cmp(&nb.len()).then_with(|| na.cmp(nb));
                    if ord != Equal {
                        return ord;
                    }
                } else if ca != cb {
                    return ca.cmp(&cb);
                }
            }
        }
    }
}

/// Resolve the repository root from the conf path:
/// `<root>/conf/distributions` → `<root>`; `<root>/reprepro.conf` → `<root>`.
pub(crate) fn repo_root(conf_path: &Path) -> PathBuf {
    let parent = conf_path.parent().unwrap_or(Path::new("."));
    if parent.file_name().is_some_and(|n| n == "conf") {
        parent.parent().unwrap_or(parent).to_path_buf()
    } else {
        parent.to_path_buf()
    }
}

/// One index row: control stanza plus generated `Filename`/`Size`/sums.
struct IndexEntry {
    package: String,
    version: String,
    stanza: String,
    filename: String,
    size: u64,
    md5: String,
    sha1: String,
    sha256: String,
}

/// `conf/override` deb822 stanzas mapping `Package:`/`Source:` names to
/// a `Component:` — reprepro's mechanism for assigning packages to
/// components without `-C`. Returns lowercase name -> component.
pub(crate) fn load_component_overrides(conf_path: &Path) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let override_file = conf_path
        .parent()
        .map(|p| p.join("override"))
        .unwrap_or_else(|| PathBuf::from("override"));
    let Ok(text) = fs::read_to_string(&override_file) else {
        return map;
    };
    let mut package = String::new();
    let mut source = String::new();
    let mut component = String::new();
    let flush = |package: &mut String,
                 source: &mut String,
                 component: &mut String,
                 map: &mut BTreeMap<String, String>| {
        if !component.is_empty() {
            for name in [package.as_str(), source.as_str()] {
                if !name.is_empty() {
                    map.insert(name.to_lowercase(), component.clone());
                }
            }
        }
        package.clear();
        source.clear();
        component.clear();
    };
    for line in text.lines() {
        if line.trim().is_empty() {
            flush(&mut package, &mut source, &mut component, &mut map);
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            let v = v.trim().to_string();
            match k.trim() {
                "Package" => package = v,
                "Source" => source = v,
                "Component" => component = v,
                _ => {}
            }
        }
    }
    flush(&mut package, &mut source, &mut component, &mut map);
    map
}

/// Resolve the target component for a package: `-C` wins, then a
/// single-component conf, then the `conf/override` file.
pub(crate) fn resolve_component(
    opts: &IncludeOpts,
    conf: &Conf,
    overrides: &BTreeMap<String, String>,
    package: &str,
    source_name: &str,
) -> Result<String, IncludeError> {
    if let Some(c) = &opts.component {
        return Ok(c.clone());
    }
    if conf.components.len() == 1 {
        return Ok(conf.components[0].clone());
    }
    for name in [package, source_name] {
        if let Some(c) = overrides.get(&name.to_lowercase()) {
            return Ok(c.clone());
        }
    }
    Err(IncludeError::NoComponent(format!(
        "{package} ({source_name})"
    )))
}

/// Copy `debs` into the pool and regenerate affected `Packages` indices.
///
/// `conf_path` locates `reprepro.conf`/`distributions`; the repo root is
/// derived from it. Returns the `dists/` index paths written.
pub fn include_debs(
    conf_path: &Path,
    conf: &Conf,
    debs: &[PathBuf],
    opts: &IncludeOpts,
) -> Result<Vec<String>, IncludeError> {
    if conf.codename.is_empty() {
        return Err(IncludeError::Control(
            "conf has no Codename; cannot place packages".to_string(),
        ));
    }
    let root = repo_root(conf_path);
    let overrides = load_component_overrides(conf_path);
    let mut touched: Vec<(String, String)> = Vec::new(); // (component, arch)

    for deb in debs {
        let ctl = deb_control(deb)?;
        let component = resolve_component(opts, conf, &overrides, &ctl.package, &ctl.source_name)?;
        if !conf.components.iter().any(|c| c == &component) {
            return Err(IncludeError::Control(format!(
                "component {component:?} not in conf Components"
            )));
        }
        if let Some(a) = &opts.arch {
            if &ctl.architecture != a && ctl.architecture != "all" {
                return Err(IncludeError::BadArchitecture(format!(
                    "{} is {}, not {a}",
                    ctl.package, ctl.architecture
                )));
            }
        }
        if ctl.architecture != "all" && !conf.architectures.iter().any(|a| a == &ctl.architecture) {
            return Err(IncludeError::BadArchitecture(format!(
                "{} ({}) not in Architectures",
                ctl.package, ctl.architecture
            )));
        }

        let filename = deb
            .file_name()
            .ok_or_else(|| IncludeError::Deb(format!("{}: no filename", deb.display())))?
            .to_string_lossy()
            .to_string();
        let rel = pool_path(&component, &ctl.source_name, &filename);
        let dest = root.join(&rel);
        if let Some(p) = dest.parent() {
            fs::create_dir_all(p)
                .map_err(|e| IncludeError::Io(format!("mkdir {}: {e}", p.display())))?;
        }
        fs::copy(deb, &dest).map_err(|e| {
            IncludeError::Io(format!("copy {} -> {}: {e}", deb.display(), dest.display()))
        })?;

        for arch in &conf.architectures {
            if arch == "all" {
                continue;
            }
            if ctl.architecture == "all" || ctl.architecture == *arch {
                let pair = (component.clone(), arch.clone());
                if !touched.contains(&pair) {
                    touched.push(pair);
                }
            }
        }
    }

    let mut written = Vec::new();
    for (component, arch) in touched {
        written.push(regenerate_packages_index(&root, conf, &component, &arch)?);
        if let Some(p) = maybe_regenerate_contents(&root, conf, &component, &arch)? {
            written.push(p);
        }
    }
    written.extend(finish_distribution(&root, conf)?);
    Ok(written)
}

/// Shared tail of every include command: regenerate the unsigned
/// `Release`, sign it when `SignWith` is configured, and refresh
/// Release-level `by-hash/` copies. Returns the `dists/` paths written.
pub(crate) fn finish_distribution(root: &Path, conf: &Conf) -> Result<Vec<String>, IncludeError> {
    let mut written = vec![regenerate_release(root, conf)?];
    if !conf.sign_with.is_empty() {
        written.extend(sign_release(root, conf)?);
    }
    written.extend(release_byhash(root, conf)?);
    Ok(written)
}

/// `by-hash/<ALGO>/<hash>` copies of every index file directly inside
/// `dir` (`Packages`, `Packages.gz`, `Sources`, `Sources.gz`, ...).
/// Rebuilt wholesale so stale hashes cannot linger.
pub(crate) fn write_index_byhash(dir: &Path) -> Result<(), IncludeError> {
    let by_hash = dir.join("by-hash");
    if by_hash.exists() {
        fs::remove_dir_all(&by_hash)
            .map_err(|e| IncludeError::Io(format!("rm {}: {e}", by_hash.display())))?;
    }
    let mut entries = fs::read_dir(dir)
        .map_err(|e| IncludeError::Io(format!("read_dir {}: {e}", dir.display())))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| IncludeError::Io(e.to_string()))?;
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        if !e.file_type().map(|t| t.is_file()).unwrap_or(false) {
            continue;
        }
        let name = e.file_name();
        if name == "by-hash" {
            continue;
        }
        let src = e.path();
        for (algo_dir, tool) in [
            ("MD5", "md5sum"),
            ("SHA1", "sha1sum"),
            ("SHA256", "sha256sum"),
        ] {
            let hash = file_sum(tool, &src)?;
            let dst_dir = by_hash.join(algo_dir);
            fs::create_dir_all(&dst_dir)
                .map_err(|e| IncludeError::Io(format!("mkdir {}: {e}", dst_dir.display())))?;
            fs::copy(&src, dst_dir.join(&hash))
                .map_err(|e| IncludeError::Io(format!("copy {}: {e}", src.display())))?;
        }
    }
    Ok(())
}

/// `dists/<codename>/by-hash/<ALGO>/<hash>` copies of the Release-level
/// files (`Release`, `InRelease`, `Release.gpg`, and per-key `.*`
/// variants). Rebuilt wholesale; must run after signing so the signed
/// artifacts are covered. Returns the `by-hash/` paths written.
pub fn release_byhash(root: &Path, conf: &Conf) -> Result<Vec<String>, IncludeError> {
    let dir = root.join("dists").join(&conf.codename);
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let by_hash = dir.join("by-hash");
    if by_hash.exists() {
        fs::remove_dir_all(&by_hash)
            .map_err(|e| IncludeError::Io(format!("rm {}: {e}", by_hash.display())))?;
    }
    let mut entries = fs::read_dir(&dir)
        .map_err(|e| IncludeError::Io(format!("read_dir {}: {e}", dir.display())))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| IncludeError::Io(e.to_string()))?;
    entries.sort_by_key(|e| e.file_name());
    let mut written = Vec::new();
    for e in entries {
        if !e.file_type().map(|t| t.is_file()).unwrap_or(false) {
            continue;
        }
        let name = e.file_name().to_string_lossy().to_string();
        if !(name == "Release"
            || name == "InRelease"
            || name.starts_with("Release.")
            || name.starts_with("InRelease."))
        {
            continue;
        }
        let p = e.path();
        for (algo_dir, tool) in [
            ("MD5", "md5sum"),
            ("SHA1", "sha1sum"),
            ("SHA256", "sha256sum"),
        ] {
            let hash = file_sum(tool, &p)?;
            let dst_dir = by_hash.join(algo_dir);
            fs::create_dir_all(&dst_dir)
                .map_err(|e| IncludeError::Io(format!("mkdir {}: {e}", dst_dir.display())))?;
            fs::copy(&p, dst_dir.join(&hash))
                .map_err(|e| IncludeError::Io(format!("copy {}: {e}", p.display())))?;
        }
        written.push(format!("dists/{}/by-hash/*/{}", conf.codename, name));
    }
    Ok(written)
}

/// Sign `dists/<codename>/Release` for every `SignWith` key: the first
/// key produces `InRelease` (clearsign) and `Release.gpg` (detached);
/// additional keys produce `InRelease.<key>`/`Release.gpg.<key>`.
/// Uses `gpg --batch` honoring `GNUPGHOME`.
pub fn sign_release(root: &Path, conf: &Conf) -> Result<Vec<String>, IncludeError> {
    let release = root.join("dists").join(&conf.codename).join("Release");
    if !release.is_file() {
        return Err(IncludeError::Io(format!(
            "cannot sign: {} missing",
            release.display()
        )));
    }
    let mut written = Vec::new();
    for (i, key) in conf.sign_with.iter().enumerate() {
        let suffix = if i == 0 {
            String::new()
        } else {
            format!(".{key}")
        };
        let inrelease = root
            .join("dists")
            .join(&conf.codename)
            .join(format!("InRelease{suffix}"));
        let gpg = root
            .join("dists")
            .join(&conf.codename)
            .join(format!("Release.gpg{suffix}"));
        for (out, args) in [
            (
                &inrelease,
                vec!["--batch", "--yes", "--clearsign", "--local-user"],
            ),
            (
                &gpg,
                vec!["--batch", "--yes", "--detach-sign", "--local-user"],
            ),
        ] {
            let mut cmd = Command::new("gpg");
            cmd.args(args).arg(key).arg("-o").arg(out).arg(&release);
            let st = cmd
                .status()
                .map_err(|e| IncludeError::Io(format!("cannot run gpg: {e}")))?;
            if !st.success() {
                return Err(IncludeError::Io(format!(
                    "gpg signing with {key} failed ({st})"
                )));
            }
        }
        written.push(format!("dists/{}/InRelease{suffix}", conf.codename));
        written.push(format!("dists/{}/Release.gpg{suffix}", conf.codename));
    }
    Ok(written)
}

/// Collect every file under `dir` except `Release*`, `InRelease`, and
/// `by-hash/` contents — the set a Release file checksums.
fn collect_release_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), IncludeError> {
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
            if e.file_name() != "by-hash" {
                collect_release_files(&p, out)?;
            }
        } else {
            let name = e.file_name().to_string_lossy().to_string();
            if !(name == "Release"
                || name == "Release.gpg"
                || name == "InRelease"
                || name.starts_with("Release.")
                || name.starts_with("InRelease."))
            {
                out.push(p);
            }
        }
    }
    Ok(())
}

/// RFC-2822 UTC date via system `date` (no time-formatting deps).
fn http_date() -> Result<String, IncludeError> {
    let out = Command::new("date")
        .args(["-u", "+%a, %d %b %Y %H:%M:%S UTC"])
        .output()
        .map_err(|e| IncludeError::Io(format!("cannot run date: {e}")))?;
    if !out.status.success() {
        return Err(IncludeError::Io("date failed".to_string()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Regenerate `dists/<codename>/Release` (unsigned) with `MD5Sum`,
/// `SHA1`, and `SHA256` sections over every index file present.
/// Signing (`Release.gpg`/`InRelease`) remains an external step.
fn regenerate_release(root: &Path, conf: &Conf) -> Result<String, IncludeError> {
    let dists_dir = root.join("dists").join(&conf.codename);
    let mut files = Vec::new();
    collect_release_files(&dists_dir, &mut files)?;
    files.sort();

    let mut md5 = String::new();
    let mut sha1 = String::new();
    let mut sha256 = String::new();
    for f in &files {
        let rel = f
            .strip_prefix(&dists_dir)
            .map_err(|e| IncludeError::Io(e.to_string()))?
            .to_string_lossy()
            .replace('\\', "/");
        let size = fs::metadata(f)
            .map_err(|e| IncludeError::Io(format!("stat {}: {e}", f.display())))?
            .len();
        md5.push_str(&format!(" {} {} {}\n", file_sum("md5sum", f)?, size, rel));
        sha1.push_str(&format!(" {} {} {}\n", file_sum("sha1sum", f)?, size, rel));
        sha256.push_str(&format!(
            " {} {} {}\n",
            file_sum("sha256sum", f)?,
            size,
            rel
        ));
    }

    let mut text = crate::render_release_header(conf);
    text.push_str(&format!("Date: {}\n", http_date()?));
    // Checksum sections stay in the same deb822 paragraph — a blank line
    // here would end the stanza and apt would ignore the hashes.
    text.push_str("MD5Sum:\n");
    text.push_str(&md5);
    text.push_str("SHA1:\n");
    text.push_str(&sha1);
    text.push_str("SHA256:\n");
    text.push_str(&sha256);

    let release = dists_dir.join("Release");
    fs::create_dir_all(&dists_dir)
        .map_err(|e| IncludeError::Io(format!("mkdir {}: {e}", dists_dir.display())))?;
    fs::write(&release, &text)
        .map_err(|e| IncludeError::Io(format!("write {}: {e}", release.display())))?;
    Ok(format!("dists/{}/Release", conf.codename))
}

/// Regenerate `dists/<codename>/<component>/binary-<arch>/Packages[.gz]`
/// from every `.deb` under `pool/<component>/` matching `arch` or `all`.
pub(crate) fn regenerate_packages_index(
    root: &Path,
    conf: &Conf,
    component: &str,
    arch: &str,
) -> Result<String, IncludeError> {
    let mut debs = Vec::new();
    collect_debs(&root.join("pool").join(component), &mut debs)?;

    let mut entries = Vec::new();
    for p in debs {
        let ctl = deb_control(&p)?;
        if ctl.architecture != arch && ctl.architecture != "all" {
            continue;
        }
        let rel = p
            .strip_prefix(root)
            .map_err(|e| IncludeError::Io(e.to_string()))?
            .to_string_lossy()
            .replace('\\', "/");
        let size = fs::metadata(&p)
            .map_err(|e| IncludeError::Io(format!("stat {}: {e}", p.display())))?
            .len();
        entries.push(IndexEntry {
            package: ctl.package,
            version: ctl.version,
            stanza: ctl.stanza,
            filename: rel,
            size,
            md5: file_sum("md5sum", &p)?,
            sha1: file_sum("sha1sum", &p)?,
            sha256: file_sum("sha256sum", &p)?,
        });
    }
    entries.sort_by(|a, b| {
        a.package
            .cmp(&b.package)
            .then_with(|| version_cmp(&a.version, &b.version))
            .then_with(|| a.filename.cmp(&b.filename))
    });

    let mut text = String::new();
    for e in &entries {
        text.push_str(&e.stanza);
        text.push_str(&format!(
            "\nFilename: {}\nSize: {}\nMD5sum: {}\nSHA1: {}\nSHA256: {}\n\n",
            e.filename, e.size, e.md5, e.sha1, e.sha256
        ));
    }

    let dir = root
        .join("dists")
        .join(&conf.codename)
        .join(component)
        .join(format!("binary-{arch}"));
    fs::create_dir_all(&dir)
        .map_err(|e| IncludeError::Io(format!("mkdir {}: {e}", dir.display())))?;
    let plain = dir.join("Packages");
    let old = fs::read_to_string(&plain).ok();
    fs::write(&plain, &text)
        .map_err(|e| IncludeError::Io(format!("write {}: {e}", plain.display())))?;
    // Packages.gz via system gzip (this crate has no compression deps).
    let gz = dir.join("Packages.gz");
    let file = fs::File::create(&gz)
        .map_err(|e| IncludeError::Io(format!("create {}: {e}", gz.display())))?;
    let status = Command::new("gzip")
        .arg("-n")
        .arg("-c")
        .arg(&plain)
        .stdout(file)
        .status()
        .map_err(|e| IncludeError::Io(format!("cannot run gzip: {e}")))?;
    if !status.success() {
        return Err(IncludeError::Io("gzip failed".to_string()));
    }

    // by-hash/ copies: apt fetches indices via
    // dists/<codename>/<component>/binary-<arch>/by-hash/<ALGO>/<hash>.
    maybe_write_pdiff(&dir, "Packages", old.as_deref(), &text, conf)?;
    write_index_byhash(&dir)?;

    Ok(format!(
        "dists/{}/{}/binary-{arch}/Packages",
        conf.codename, component
    ))
}

/// Write `<name>.diff.gz` — a gzipped unified diff of the previous index
/// text vs the new one — when `conf.pdiffs` is set and the content
/// changed. Removes a stale diff when the index is unchanged or had no
/// predecessor. `name` is the index basename (e.g. `Packages`).
pub(crate) fn maybe_write_pdiff(
    dir: &Path,
    name: &str,
    old: Option<&str>,
    new: &str,
    conf: &Conf,
) -> Result<(), IncludeError> {
    if !conf.pdiffs {
        return Ok(());
    }
    let diff_path = dir.join(format!("{name}.diff.gz"));
    let Some(old) = old else {
        fs::remove_file(&diff_path).ok();
        return Ok(());
    };
    if old == new {
        fs::remove_file(&diff_path).ok();
        return Ok(());
    }
    let old_path = dir.join(format!(".{name}.pdiff-old"));
    fs::write(&old_path, old)
        .map_err(|e| IncludeError::Io(format!("write {}: {e}", old_path.display())))?;
    let out = Command::new("diff")
        .arg("-u")
        .arg("--label")
        .arg(format!("a/{name}"))
        .arg("--label")
        .arg(format!("b/{name}"))
        .arg(&old_path)
        .arg(dir.join(name))
        .output()
        .map_err(|e| IncludeError::Io(format!("cannot run diff: {e}")))?;
    fs::remove_file(&old_path).ok();
    // diff exits 1 when files differ — that is the expected case.
    if !matches!(out.status.code(), Some(0) | Some(1)) {
        return Err(IncludeError::Io(format!(
            "diff failed: {}",
            String::from_utf8_lossy(&out.stderr)
        )));
    }
    let mut child = Command::new("gzip")
        .arg("-n")
        .arg("-c")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| IncludeError::Io(format!("cannot run gzip: {e}")))?;
    use std::io::Write;
    child
        .stdin
        .take()
        .expect("piped stdin")
        .write_all(&out.stdout)
        .map_err(|e| IncludeError::Io(format!("write gzip stdin: {e}")))?;
    let gz = child
        .wait_with_output()
        .map_err(|e| IncludeError::Io(format!("gzip wait: {e}")))?;
    if !gz.status.success() {
        return Err(IncludeError::Io("gzip failed".to_string()));
    }
    fs::write(&diff_path, &gz.stdout)
        .map_err(|e| IncludeError::Io(format!("write {}: {e}", diff_path.display())))?;
    Ok(())
}

/// Member paths of a `.deb`'s `data.tar` via `dpkg-deb --fsys-tarfile`
/// piped to `tar -t`. Names are normalized (leading `./` stripped).
fn deb_member_list(deb: &Path) -> Result<Vec<String>, IncludeError> {
    use std::process::Stdio;
    let mut dpkg = Command::new("dpkg-deb")
        .arg("--fsys-tarfile")
        .arg(deb)
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| IncludeError::Io(format!("cannot run dpkg-deb: {e}")))?;
    let out = Command::new("tar")
        .arg("-t")
        .stdin(dpkg.stdout.take().expect("piped stdout"))
        .output()
        .map_err(|e| IncludeError::Io(format!("cannot run tar: {e}")))?;
    let st = dpkg
        .wait()
        .map_err(|e| IncludeError::Io(format!("dpkg-deb wait: {e}")))?;
    if !st.success() || !out.status.success() {
        return Err(IncludeError::Io(format!(
            "cannot list members of {}",
            deb.display()
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let p = l.trim().trim_start_matches("./");
            if p.is_empty() || p == "." {
                None
            } else {
                Some(p.trim_end_matches('/').to_string())
            }
        })
        .collect())
}

/// Regenerate `Contents-<arch>.gz` for a component/arch when the conf
/// enables `Contents:` indices. Flat two-column table:
/// `path<ws>section/pkg[,section/pkg...]` sorted by path.
pub(crate) fn maybe_regenerate_contents(
    root: &Path,
    conf: &Conf,
    component: &str,
    arch: &str,
) -> Result<Option<String>, IncludeError> {
    if !conf.contents.iter().any(|c| c == "Contents") {
        return Ok(None);
    }
    let mut debs = Vec::new();
    collect_debs(&root.join("pool").join(component), &mut debs)?;

    // path -> qualified package names ("section/package").
    let mut table: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for p in debs {
        let ctl = deb_control(&p)?;
        if ctl.architecture != arch && ctl.architecture != "all" {
            continue;
        }
        let qname = if ctl.section.is_empty() {
            ctl.package.clone()
        } else {
            format!("{}/{}", ctl.section, ctl.package)
        };
        for member in deb_member_list(&p)? {
            let names = table.entry(member).or_default();
            if !names.contains(&qname) {
                names.push(qname.clone());
            }
        }
    }
    for names in table.values_mut() {
        names.sort();
    }

    let mut text = String::new();
    for (path, names) in &table {
        text.push_str(&format!("{path:<55} {}\n", names.join(",")));
    }

    let dir = root
        .join("dists")
        .join(&conf.codename)
        .join(component)
        .join(format!("binary-{arch}"));
    fs::create_dir_all(&dir)
        .map_err(|e| IncludeError::Io(format!("mkdir {}: {e}", dir.display())))?;
    let gz = dir.join(format!("Contents-{arch}.gz"));
    // Contents indices ship gzipped only; the previous text is recovered
    // by decompressing the existing .gz (the plain file is removed).
    let plain = dir.join(format!("Contents-{arch}"));
    let old = Command::new("gzip")
        .arg("-dc")
        .arg(&gz)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok());
    fs::write(&plain, &text)
        .map_err(|e| IncludeError::Io(format!("write {}: {e}", plain.display())))?;
    let file = fs::File::create(&gz)
        .map_err(|e| IncludeError::Io(format!("create {}: {e}", gz.display())))?;
    let status = Command::new("gzip")
        .arg("-n")
        .arg("-c")
        .arg(&plain)
        .stdout(file)
        .status()
        .map_err(|e| IncludeError::Io(format!("cannot run gzip: {e}")))?;
    if !status.success() {
        return Err(IncludeError::Io("gzip failed".to_string()));
    }
    fs::remove_file(&plain).ok();
    maybe_write_pdiff(
        &dir,
        &format!("Contents-{arch}"),
        old.as_deref(),
        &text,
        conf,
    )?;
    write_index_byhash(&dir)?;
    Ok(Some(format!(
        "dists/{}/{}/binary-{arch}/Contents-{arch}.gz",
        conf.codename, component
    )))
}

/// Depth-first walk collecting `*.deb` files under `dir`.
fn collect_debs(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), IncludeError> {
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
            collect_debs(&p, out)?;
        } else if p.extension().is_some_and(|x| x == "deb") {
            out.push(p);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_cmp_dpdp_ordering() {
        use std::cmp::Ordering::*;
        assert_eq!(version_cmp("1.0", "1.0"), Equal);
        assert_eq!(version_cmp("1.0", "1.1"), Less);
        assert_eq!(version_cmp("1.10", "1.9"), Greater);
        assert_eq!(version_cmp("1:1.0", "2:0.1"), Less); // epoch wins
        assert_eq!(version_cmp("1.0~beta", "1.0"), Less); // tilde lowest
        assert_eq!(version_cmp("1.0-1", "1.0-2"), Less); // revision
        assert_eq!(version_cmp("1.0-1", "1.0"), Greater); // revision > none
        assert_eq!(version_cmp("0.9.8", "0.9.10"), Less);
    }
}
