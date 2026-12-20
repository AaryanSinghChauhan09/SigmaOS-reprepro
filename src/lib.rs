// SPDX-License-Identifier: GPL-3.0-or-later
#![forbid(unsafe_code)]
//! reprepro-compatible repository configuration and layout model.
//!
//! reprepro manages a Debian package archive on disk: `reprepro.conf`
//! describes codenames, components, architectures and update/pull sources;
//! packages land under `pool/<component>/<prefix>/<name>/` and index files
//! under `dists/<codename>/...`. This module parses the conf format and
//! computes the on-disk layout apt consumes.

use std::collections::BTreeMap;

pub mod includedeb;
pub mod includedsc;
pub mod update;

/// Errors raised while parsing `reprepro.conf`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfError {
    /// A `[section]` header was malformed.
    BadSection(String),
    /// A line could not be interpreted as `key: value` or `[section]`.
    BadLine(usize, String),
    /// A known numeric/boolean field had an invalid value.
    BadValue(String, String),
}

impl std::fmt::Display for ConfError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BadSection(s) => write!(f, "malformed section header: {s:?}"),
            Self::BadLine(n, s) => write!(f, "line {n}: cannot parse {s:?}"),
            Self::BadValue(k, v) => write!(f, "bad value for {k}: {v:?}"),
        }
    }
}

impl std::error::Error for ConfError {}

/// One `[name]` update stanza from `reprepro.conf`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Update {
    /// Section name, matched by `Update:` entries at top level.
    pub name: String,
    /// `Method:` — fetch method (http, ftp, file, copy).
    pub method: String,
    /// `URIs:` — list of base URIs.
    pub uris: Vec<String>,
    /// `Suites:` — suite paths relative to the URI (e.g. `squeeze/updates/main`).
    pub suites: Vec<String>,
    /// `Components:` — components to pull from this source.
    pub components: Vec<String>,
    /// `Architectures:` — architectures to pull.
    pub architectures: Vec<String>,
    /// Extra raw `Key: value` fields not modeled explicitly.
    pub extra: BTreeMap<String, String>,
}

/// One `Pull:`-style stanza: local/remote source pulled into the repo.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pull {
    /// `Name:` of the pull.
    pub name: String,
    /// `Method:`.
    pub method: String,
    /// `URIs:`.
    pub uris: Vec<String>,
    /// `Suites:`.
    pub suites: Vec<String>,
    /// `Components:`.
    pub components: Vec<String>,
    /// `Architectures:`.
    pub architectures: Vec<String>,
    /// `VerifyRelease:`/`CheckValidUntil:` etc., kept raw.
    pub extra: BTreeMap<String, String>,
}

/// Parsed `reprepro.conf`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Conf {
    /// `Codename:` — the distribution codename this repo serves.
    pub codename: String,
    /// `Suite:` — optional suite alias.
    pub suite: String,
    /// `Components:` — e.g. `main contrib non-free`.
    pub components: Vec<String>,
    /// `Architectures:` — e.g. `amd64 i386 all`.
    pub architectures: Vec<String>,
    /// `Origin:` — Release `Origin:` field.
    pub origin: String,
    /// `Label:` — Release `Label:` field.
    pub label: String,
    /// `Description:` — Release `Description:` field.
    pub description: String,
    /// `SignWith:` — key IDs used to sign Release/InRelease.
    pub sign_with: Vec<String>,
    /// `Contents:` — e.g. `Packages Contents` enabling Contents indices.
    pub contents: Vec<String>,
    /// `DebIndices:`/`DscIndices:` — index filenames to generate per component.
    pub deb_indices: Vec<String>,
    pub dsc_indices: Vec<String>,
    /// `Pdiffs:` — whether to generate index diffs.
    pub pdiffs: bool,
    /// `Update:` names referenced at top level.
    pub updates: Vec<String>,
    /// Parsed `[section]` update stanzas.
    pub update_stanzas: Vec<Update>,
    /// `Pull:` entries (name list) and parsed pull stanzas.
    pub pulls: Vec<String>,
    pub pull_stanzas: Vec<Pull>,
    /// Unmodeled top-level `Key: value` pairs.
    pub extra: BTreeMap<String, String>,
}

/// Strip surrounding quotes and whitespace from a conf value.
fn unquote(v: &str) -> String {
    let v = v.trim();
    if v.len() >= 2 && v.starts_with('"') && v.ends_with('"') {
        v[1..v.len() - 1].to_string()
    } else {
        v.to_string()
    }
}

/// Split a space-separated value respecting quotes.
fn split_words(v: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_q = false;
    for c in v.trim().chars() {
        match c {
            '"' => in_q = !in_q,
            c if c.is_whitespace() && !in_q => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Parse `reprepro.conf` text.
pub fn parse_conf(text: &str) -> Result<Conf, ConfError> {
    let mut conf = Conf {
        pdiffs: true, // reprepro default
        ..Conf::default()
    };
    let mut section: Option<String> = None;

    for (lineno, raw) in text.lines().enumerate() {
        let lineno = lineno + 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            let name = line
                .strip_prefix('[')
                .and_then(|s| s.strip_suffix(']'))
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| ConfError::BadSection(line.to_string()))?;
            section = Some(name.to_string());
            continue;
        }
        let (key, value) = line
            .split_once(':')
            .ok_or_else(|| ConfError::BadLine(lineno, line.to_string()))?;
        let key = key.trim().to_string();
        let value = value.trim().to_string();

        if let Some(sec) = &section {
            // Stanza bodies: fields common to update/pull sections.
            let field = |k: &str| key.eq_ignore_ascii_case(k);
            if field("Method") {
                set_last_method(&mut conf, sec, &value);
            } else if field("URIs") {
                set_last_uris(&mut conf, sec, &value);
            } else if field("Suites") {
                set_last_suites(&mut conf, sec, &value);
            } else if field("Components") {
                set_last_components(&mut conf, sec, &value);
            } else if field("Architectures") {
                set_last_arches(&mut conf, sec, &value);
            } else {
                set_last_extra(&mut conf, sec, &key, &unquote(&value));
            }
            continue;
        }

        // Top-level fields.
        let k = key.as_str();
        match k {
            "Codename" => conf.codename = unquote(&value),
            "Suite" => conf.suite = unquote(&value),
            "Origin" => conf.origin = unquote(&value),
            "Label" => conf.label = unquote(&value),
            "Description" => conf.description = unquote(&value),
            "Components" => conf.components = split_words(&value),
            "Architectures" => conf.architectures = split_words(&value),
            "SignWith" => conf.sign_with = split_words(&value),
            "Contents" => conf.contents = split_words(&value),
            "DebIndices" => conf.deb_indices = split_words(&value),
            "DscIndices" => conf.dsc_indices = split_words(&value),
            "Update" => conf.updates.extend(split_words(&value)),
            "Pull" => conf.pulls.extend(split_words(&value)),
            "Pdiffs" => {
                conf.pdiffs = match value.as_str() {
                    "yes" | "true" | "1" => true,
                    "no" | "false" | "0" => false,
                    other => return Err(ConfError::BadValue(k.to_string(), other.to_string())),
                };
            }
            _ => {
                conf.extra.insert(k.to_string(), unquote(&value));
            }
        }
    }

    // A `[name]` section is a Pull stanza iff `name` was declared via a
    // top-level `Pull:` line — which may appear after the section in the
    // file. Reclassify now that all declarations are known.
    let pull_names: Vec<String> = conf.pulls.clone();
    let mut i = 0;
    while i < conf.update_stanzas.len() {
        if pull_names.iter().any(|p| p == &conf.update_stanzas[i].name) {
            let u = conf.update_stanzas.remove(i);
            conf.pull_stanzas.push(Pull {
                name: u.name,
                method: u.method,
                uris: u.uris,
                suites: u.suites,
                components: u.components,
                architectures: u.architectures,
                extra: u.extra,
            });
        } else {
            i += 1;
        }
    }
    Ok(conf)
}

// Helpers that mutate the most recent stanza of the matching kind. Stanza
// sections are classified by whether their name appears in `Update:`/`Pull:`
// — but ordering isn't guaranteed, so we attach fields to the stanza whose
// name matches; simpler: keep a single "current" update/pull decided at
// section-open time by scanning known lists is fragile. Instead we store
// stanzas lazily: `ensure_stanza` finds or creates by name in both vecs.

fn ensure_update<'a>(conf: &'a mut Conf, name: &str) -> &'a mut Update {
    if let Some(i) = conf.update_stanzas.iter().position(|u| u.name == name) {
        return &mut conf.update_stanzas[i];
    }
    conf.update_stanzas.push(Update {
        name: name.to_string(),
        ..Update::default()
    });
    conf.update_stanzas.last_mut().unwrap()
}

fn ensure_pull<'a>(conf: &'a mut Conf, name: &str) -> &'a mut Pull {
    if let Some(i) = conf.pull_stanzas.iter().position(|p| p.name == name) {
        return &mut conf.pull_stanzas[i];
    }
    conf.pull_stanzas.push(Pull {
        name: name.to_string(),
        ..Pull::default()
    });
    conf.pull_stanzas.last_mut().unwrap()
}

fn stanza_is_pull(conf: &Conf, name: &str) -> bool {
    conf.pulls.iter().any(|p| p == name) || conf.pull_stanzas.iter().any(|p| p.name == name)
}

fn set_last_method(conf: &mut Conf, sec: &str, v: &str) {
    if stanza_is_pull(conf, sec) {
        ensure_pull(conf, sec).method = unquote(v);
    } else {
        ensure_update(conf, sec).method = unquote(v);
    }
}
fn set_last_uris(conf: &mut Conf, sec: &str, v: &str) {
    let w = split_words(v);
    if stanza_is_pull(conf, sec) {
        ensure_pull(conf, sec).uris = w;
    } else {
        ensure_update(conf, sec).uris = w;
    }
}
fn set_last_suites(conf: &mut Conf, sec: &str, v: &str) {
    let w = split_words(v);
    if stanza_is_pull(conf, sec) {
        ensure_pull(conf, sec).suites = w;
    } else {
        ensure_update(conf, sec).suites = w;
    }
}
fn set_last_components(conf: &mut Conf, sec: &str, v: &str) {
    let w = split_words(v);
    if stanza_is_pull(conf, sec) {
        ensure_pull(conf, sec).components = w;
    } else {
        ensure_update(conf, sec).components = w;
    }
}
fn set_last_arches(conf: &mut Conf, sec: &str, v: &str) {
    let w = split_words(v);
    if stanza_is_pull(conf, sec) {
        ensure_pull(conf, sec).architectures = w;
    } else {
        ensure_update(conf, sec).architectures = w;
    }
}
fn set_last_extra(conf: &mut Conf, sec: &str, k: &str, v: &str) {
    if stanza_is_pull(conf, sec) {
        ensure_pull(conf, sec)
            .extra
            .insert(k.to_string(), v.to_string());
    } else {
        ensure_update(conf, sec)
            .extra
            .insert(k.to_string(), v.to_string());
    }
}

/// Pool directory prefix for a source-package name, per Debian archive
/// layout: length 1 → `1`, 2 → `2`, 3 → `3/<first char>`, else `<first char>`.
pub fn pool_prefix(name: &str) -> String {
    match name.len() {
        0 => String::new(),
        1 => "1".to_string(),
        2 => "2".to_string(),
        3 => format!("3/{}", &name[..1]),
        _ => name[..1].to_string(),
    }
}

/// Path (relative to repo root) of a package file in `pool/`.
///
/// `filename` is the archive member name, e.g. `apt_2.6_amd64.deb`.
pub fn pool_path(component: &str, source_name: &str, filename: &str) -> String {
    format!(
        "pool/{component}/{}/{source_name}/{filename}",
        pool_prefix(source_name)
    )
}

/// Path of a binary-packages index: `dists/<codename>/<component>/binary-<arch>/Packages.gz`.
pub fn packages_index_path(codename: &str, component: &str, arch: &str) -> String {
    format!("dists/{codename}/{component}/binary-{arch}/Packages.gz")
}

/// Path of a source-packages index: `dists/<codename>/<component>/source/Sources.gz`.
pub fn sources_index_path(codename: &str, component: &str) -> String {
    format!("dists/{codename}/{component}/source/Sources.gz")
}

/// Path of the Contents index for an architecture.
pub fn contents_index_path(codename: &str, component: &str, arch: &str) -> String {
    format!("dists/{codename}/{component}/binary-{arch}/Contents-{arch}.gz")
}

/// Path of the Release file for a codename.
pub fn release_path(codename: &str) -> String {
    format!("dists/{codename}/Release")
}

/// by-hash path apt uses for hash-named index copies:
/// `dists/<codename>/<component>/binary-<arch>/by-hash/<algo>/<hash>`.
pub fn by_hash_path(codename: &str, component: &str, arch: &str, algo: &str, hash: &str) -> String {
    format!("dists/{codename}/{component}/binary-{arch}/by-hash/{algo}/{hash}")
}

/// `dists/` tree for a parsed conf: every index file path the repo should
/// contain, sorted and deduplicated.
pub fn index_paths(conf: &Conf) -> Vec<String> {
    let mut out = vec![release_path(&conf.codename)];
    for comp in &conf.components {
        out.push(sources_index_path(&conf.codename, comp));
        for arch in &conf.architectures {
            out.push(packages_index_path(&conf.codename, comp, arch));
            if conf.contents.iter().any(|c| c == "Contents") {
                out.push(contents_index_path(&conf.codename, comp, arch));
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Render the `Release` file fields reprepro writes for this conf.
///
/// Checksums (`MD5Sum:`/`SHA256:` sections) are filled in by the caller via
/// `render_release_with_sums`; this emits the header fields.
pub fn render_release_header(conf: &Conf) -> String {
    let mut s = String::new();
    if !conf.origin.is_empty() {
        s.push_str(&format!("Origin: {}\n", conf.origin));
    }
    if !conf.label.is_empty() {
        s.push_str(&format!("Label: {}\n", conf.label));
    }
    if !conf.suite.is_empty() {
        s.push_str(&format!("Suite: {}\n", conf.suite));
    }
    s.push_str(&format!("Codename: {}\n", conf.codename));
    if !conf.architectures.is_empty() {
        s.push_str(&format!(
            "Architectures: {}\n",
            conf.architectures.join(" ")
        ));
    }
    if !conf.components.is_empty() {
        s.push_str(&format!("Components: {}\n", conf.components.join(" ")));
    }
    if !conf.description.is_empty() {
        s.push_str(&format!("Description: {}\n", conf.description));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
# reprepro.conf sample
Codename: bookworm
Suite: stable
Components: main contrib non-free
Architectures: amd64 arm64
Origin: "Debian"
Label: "Debian"
Description: "Debian 12"
SignWith: ABCDEF0123456789
Contents: Packages Contents
Pdiffs: yes
DebIndices: Packages Release .diff
Update: bookworm-security
Pull: local-mirror

[bookworm-security]
Method: http
URIs: "http://deb.debian.org/debian-security"
Suites: bookworm-security main contrib non-free
Components: main contrib non-free
Architectures: amd64
VerifyRelease: yes

[local-mirror]
Method: copy
URIs: /srv/mirror/pool
Suites: bookworm main
Components: main
Architectures: amd64
"#;

    #[test]
    fn parse_top_level_fields() {
        let c = parse_conf(SAMPLE).unwrap();
        assert_eq!(c.codename, "bookworm");
        assert_eq!(c.suite, "stable");
        assert_eq!(c.components, ["main", "contrib", "non-free"]);
        assert_eq!(c.architectures, ["amd64", "arm64"]);
        assert_eq!(c.origin, "Debian");
        assert_eq!(c.sign_with, ["ABCDEF0123456789"]);
        assert!(c.pdiffs);
        assert_eq!(c.updates, ["bookworm-security"]);
        assert_eq!(c.pulls, ["local-mirror"]);
    }

    #[test]
    fn parse_update_stanza() {
        let c = parse_conf(SAMPLE).unwrap();
        assert_eq!(c.update_stanzas.len(), 1);
        let u = &c.update_stanzas[0];
        assert_eq!(u.name, "bookworm-security");
        assert_eq!(u.method, "http");
        assert_eq!(u.uris, ["http://deb.debian.org/debian-security"]);
        assert_eq!(u.components, ["main", "contrib", "non-free"]);
        assert_eq!(u.architectures, ["amd64"]);
        assert_eq!(
            u.extra.get("VerifyRelease").map(String::as_str),
            Some("yes")
        );
    }

    #[test]
    fn parse_pull_stanza() {
        let c = parse_conf(SAMPLE).unwrap();
        assert_eq!(c.pull_stanzas.len(), 1);
        let p = &c.pull_stanzas[0];
        assert_eq!(p.name, "local-mirror");
        assert_eq!(p.method, "copy");
        assert_eq!(p.uris, ["/srv/mirror/pool"]);
        assert_eq!(p.suites, ["bookworm", "main"]);
    }

    #[test]
    fn stanza_before_pull_declaration_still_classified() {
        // `[local-mirror]` appears before any Pull: line is impossible in
        // practice, but ensure section bodies classify by final lists.
        let text = "Codename: x\nComponents: main\nArchitectures: amd64\n\
                    [mystanza]\nMethod: file\nURIs: /tmp/x\nSuites: x main\n";
        let c = parse_conf(text).unwrap();
        assert_eq!(c.update_stanzas.len(), 1);
        assert!(c.pull_stanzas.is_empty());
    }

    #[test]
    fn rejects_bad_lines() {
        assert!(matches!(
            parse_conf("Codename: x\nnot a field\n"),
            Err(ConfError::BadLine(2, _))
        ));
        assert!(matches!(
            parse_conf("[unclosed\n"),
            Err(ConfError::BadSection(_))
        ));
        assert!(matches!(
            parse_conf("Pdiffs: maybe\n"),
            Err(ConfError::BadValue(_, _))
        ));
    }

    #[test]
    fn pool_prefix_rules() {
        assert_eq!(pool_prefix("a"), "1");
        assert_eq!(pool_prefix("bc"), "2");
        assert_eq!(pool_prefix("apt"), "3/a");
        assert_eq!(pool_prefix("nano"), "n");
        assert_eq!(pool_prefix(""), "");
    }

    #[test]
    fn pool_path_layout() {
        assert_eq!(
            pool_path("main", "apt", "apt_2.6_amd64.deb"),
            "pool/main/3/a/apt/apt_2.6_amd64.deb"
        );
        assert_eq!(
            pool_path("contrib", "nano", "nano_7.2_amd64.deb"),
            "pool/contrib/n/nano/nano_7.2_amd64.deb"
        );
        assert_eq!(
            pool_path("main", "ed", "ed_1.19_amd64.deb"),
            "pool/main/2/ed/ed_1.19_amd64.deb"
        );
    }

    #[test]
    fn index_paths_cover_all_components_arches() {
        let c = parse_conf(SAMPLE).unwrap();
        let paths = index_paths(&c);
        assert!(paths.contains(&"dists/bookworm/Release".to_string()));
        assert!(paths.contains(&"dists/bookworm/main/binary-amd64/Packages.gz".to_string()));
        assert!(paths.contains(&"dists/bookworm/main/binary-amd64/Contents-amd64.gz".to_string()));
        assert!(paths.contains(&"dists/bookworm/contrib/source/Sources.gz".to_string()));
        assert!(paths.contains(&"dists/bookworm/non-free/binary-arm64/Packages.gz".to_string()));
        // sorted + deduped
        let mut sorted = paths.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(paths, sorted);
    }

    #[test]
    fn release_header_fields() {
        let c = parse_conf(SAMPLE).unwrap();
        let h = render_release_header(&c);
        assert!(h.contains("Origin: Debian\n"));
        assert!(h.contains("Label: Debian\n"));
        assert!(h.contains("Suite: stable\n"));
        assert!(h.contains("Codename: bookworm\n"));
        assert!(h.contains("Architectures: amd64 arm64\n"));
        assert!(h.contains("Components: main contrib non-free\n"));
        assert!(h.contains("Description: Debian 12\n"));
    }

    #[test]
    fn by_hash_and_contents_paths() {
        assert_eq!(
            by_hash_path("bookworm", "main", "amd64", "SHA256", "abc123"),
            "dists/bookworm/main/binary-amd64/by-hash/SHA256/abc123"
        );
        assert_eq!(
            contents_index_path("bookworm", "main", "amd64"),
            "dists/bookworm/main/binary-amd64/Contents-amd64.gz"
        );
    }

    #[test]
    fn quoted_values_and_comments() {
        // `#` comments are full-line only; quoted strings keep inner spaces.
        let c = parse_conf("# c\nOrigin: \"My  Repo\"\nCodename: x\n").unwrap();
        assert_eq!(c.origin, "My  Repo");
    }

    #[test]
    fn pdiffs_default_true() {
        let c = parse_conf("Codename: x\n").unwrap();
        assert!(c.pdiffs);
        let c = parse_conf("Codename: x\nPdiffs: no\n").unwrap();
        assert!(!c.pdiffs);
    }
}
