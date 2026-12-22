// SPDX-License-Identifier: GPL-3.0-or-later
//! Integration tests for `reprepro update` (remote fetching).
//! Pattern: Arrange -> Act -> Assert (AAA).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_root(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("sigmaos_reprepro_upd_{tag}_{nanos}"));
    fs::create_dir_all(&dir).expect("mkdir temp root");
    dir
}

fn build_deb(root: &Path, pkg: &str, version: &str, arch: &str) -> PathBuf {
    let stage = root.join(format!("stage-{pkg}"));
    fs::create_dir_all(stage.join("DEBIAN")).expect("stage DEBIAN");
    fs::create_dir_all(stage.join("usr/bin")).expect("stage usr/bin");
    fs::write(stage.join("usr/bin/tool"), "#!/bin/sh\nexit 0\n").expect("payload");
    fs::write(
        stage.join("DEBIAN/control"),
        format!(
            "Package: {pkg}\nVersion: {version}\nArchitecture: {arch}\n\
             Maintainer: SigmaOS <sigmaos@example.com>\nSection: utils\n\
             Priority: optional\nDescription: test package {pkg}\n"
        ),
    )
    .expect("control");
    let deb = root.join(format!("{pkg}_{version}_{arch}.deb"));
    let st = Command::new("dpkg-deb")
        .args(["--build", "--root-owner-group"])
        .arg(&stage)
        .arg(&deb)
        .status()
        .expect("dpkg-deb build");
    assert!(st.success(), "dpkg-deb failed for {pkg}");
    deb
}

/// Build a minimal remote archive tree: `dists/<suite>/Release`,
/// `dists/<suite>/<comp>/binary-<arch>/Packages`, and the pool payload.
fn write_remote(root: &Path, tag: &str) -> PathBuf {
    let remote = root.join(format!("remote-{tag}"));
    let deb = build_deb(root, &format!("sigmaos-{tag}"), "1.0-1", "amd64");
    // Pool layout: pool/<comp>/<first-letter-of-source>/<source>/<file>.
    let pool_rel = format!("pool/main/s/sigmaos-{tag}/sigmaos-{tag}_1.0-1_amd64.deb");
    let pool_file = remote.join(&pool_rel);
    fs::create_dir_all(pool_file.parent().expect("pool parent")).expect("pool dir");
    fs::copy(&deb, &pool_file).expect("copy deb to remote pool");

    let dist = remote.join("dists/trixie/main/binary-amd64");
    fs::create_dir_all(&dist).expect("dist dir");
    fs::write(
        dist.join("Packages"),
        format!(
            "Package: sigmaos-{tag}\nVersion: 1.0-1\nArchitecture: amd64\n\
             Maintainer: SigmaOS <sigmaos@example.com>\nSection: utils\n\
             Priority: optional\nDescription: test package\n\
             Filename: {pool_rel}\nSize: 1\nMD5sum: 00000000000000000000000000000000\n\
             SHA256: 0000000000000000000000000000000000000000000000000000000000000000\n\n"
        ),
    )
    .expect("Packages");
    fs::write(
        remote.join("dists/trixie/Release"),
        "Origin: Remote\nLabel: Remote\nSuite: trixie\nCodename: trixie-sigmaos\n\
         Components: main\nArchitectures: amd64\n",
    )
    .expect("Release");
    remote
}

fn write_conf(root: &Path, remote: &Path) -> PathBuf {
    write_conf_full(root, remote, "Update", "")
}

/// Like [`write_conf`] but lets the test pick the stanza keyword
/// (`Update`/`Pull`) and inject extra stanza fields (e.g.
/// `VerifyRelease: yes`).
fn write_conf_full(root: &Path, remote: &Path, keyword: &str, extra: &str) -> PathBuf {
    let conf_dir = root.join("conf");
    fs::create_dir_all(&conf_dir).expect("conf dir");
    let conf = conf_dir.join("distributions");
    fs::write(
        &conf,
        format!(
            "Codename: trixie-sigmaos\nSuite: trixie-sigmaos\n\
             Components: main\nArchitectures: amd64\n\
             Origin: SigmaOS\nLabel: SigmaOS\n\n\
             {keyword}: remote\n\n\
             [remote]\nMethod: http\nURIs: \"{}\"\n\
             Suites: trixie\nComponents: main\nArchitectures: amd64\n{extra}",
            remote.display()
        ),
    )
    .expect("write conf");
    conf
}

#[test]
fn update_pulls_pool_deb_and_regenerates_indices() {
    // Arrange
    let root = temp_root("pull");
    let remote = write_remote(&root, "pull");
    let conf = write_conf(&root, &remote);
    let bin = env!("CARGO_BIN_EXE_reprepro");

    // Act
    let out = Command::new(bin)
        .arg(format!("--conf={}", conf.display()))
        .arg("update")
        .output()
        .expect("run update");

    // Assert
    assert!(
        out.status.success(),
        "update failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let pool = root.join("pool/main/s/sigmaos-pull/sigmaos-pull_1.0-1_amd64.deb");
    assert!(pool.is_file(), "pool deb missing: {}", pool.display());
    let pkgs = fs::read_to_string(root.join("dists/trixie-sigmaos/main/binary-amd64/Packages"))
        .expect("read Packages");
    assert!(pkgs.contains("Package: sigmaos-pull"));
    assert!(pkgs.contains("Filename: pool/main/s/sigmaos-pull/sigmaos-pull_1.0-1_amd64.deb"));
    assert!(root.join("dists/trixie-sigmaos/Release").is_file());
    assert!(root
        .join("dists/trixie-sigmaos/main/binary-amd64/by-hash/SHA256")
        .is_dir());
}

#[test]
fn update_codename_filter_skips_non_matching_suite() {
    // Arrange
    let root = temp_root("filter");
    let remote = write_remote(&root, "filter");
    let conf = write_conf(&root, &remote);
    let bin = env!("CARGO_BIN_EXE_reprepro");

    // Act: filter for a codename the remote Release does not declare.
    let out = Command::new(bin)
        .arg(format!("--conf={}", conf.display()))
        .args(["update", "nonexistent"])
        .output()
        .expect("run update");

    // Assert
    assert!(
        out.status.success(),
        "update failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        !root.join("pool").exists(),
        "pool should not be populated when the codename filter excludes the suite"
    );
}

#[test]
fn update_second_run_is_idempotent() {
    // Arrange
    let root = temp_root("idem");
    let remote = write_remote(&root, "idem");
    let conf = write_conf(&root, &remote);
    let bin = env!("CARGO_BIN_EXE_reprepro");

    // Act: run twice.
    for _ in 0..2 {
        let out = Command::new(bin)
            .arg(format!("--conf={}", conf.display()))
            .arg("update")
            .output()
            .expect("run update");
        assert!(
            out.status.success(),
            "update failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    // Assert: single pool entry and a parseable Packages index.
    let pkgs_path = root.join("dists/trixie-sigmaos/main/binary-amd64/Packages");
    let pkgs = fs::read_to_string(&pkgs_path).expect("read Packages");
    assert_eq!(pkgs.matches("Package: sigmaos-idem").count(), 1);
    let pool_count = fs::read_dir(root.join("pool/main/s/sigmaos-idem"))
        .expect("pool dir")
        .count();
    assert_eq!(pool_count, 1);
}

#[test]
fn pull_stanza_is_fetched_like_update() {
    // Arrange/Act/Assert per command: Pull: is the modern spelling of
    // Update: — both must feed the same fetch path, and `pull` is the
    // CLI alias for `update`.
    let bin = env!("CARGO_BIN_EXE_reprepro");
    for cmd in ["update", "pull"] {
        let tag = format!("pullkw-{cmd}");
        let root = temp_root(&tag);
        let remote = write_remote(&root, &tag);
        let conf = write_conf_full(&root, &remote, "Pull", "");
        let out = Command::new(bin)
            .arg(format!("--conf={}", conf.display()))
            .arg(cmd)
            .output()
            .expect("run command");
        assert!(
            out.status.success(),
            "{cmd} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            root.join("pool/main/s")
                .read_dir()
                .expect("pool dir")
                .next()
                .is_some(),
            "{cmd}: pool not populated"
        );
    }
}

#[test]
fn update_uses_by_hash_index_when_plain_missing() {
    // Arrange: remote serves Packages only under by-hash/SHA256/<hash>
    // and advertises it in the Release SHA256 section.
    let root = temp_root("byhash");
    let remote = write_remote(&root, "byhash");
    let dist = remote.join("dists/trixie/main/binary-amd64");
    let packages = dist.join("Packages");
    let bytes = fs::read(&packages).expect("read Packages");
    let hash = Command::new("sha256sum")
        .arg(&packages)
        .output()
        .expect("sha256sum")
        .stdout;
    let hash = String::from_utf8_lossy(&hash)
        .split_whitespace()
        .next()
        .expect("hash")
        .to_string();
    let size = bytes.len();
    let byhash_dir = dist.join("by-hash/SHA256");
    fs::create_dir_all(&byhash_dir).expect("by-hash dir");
    fs::write(byhash_dir.join(&hash), &bytes).expect("write by-hash");
    fs::remove_file(&packages).expect("remove plain Packages");
    // Advertise the index in Release.
    let release_path = remote.join("dists/trixie/Release");
    let mut release = fs::read_to_string(&release_path).expect("read Release");
    release.push_str(&format!(
        "SHA256:\n {hash} {size} main/binary-amd64/Packages\n"
    ));
    fs::write(&release_path, release).expect("write Release");
    let conf = write_conf(&root, &remote);
    let bin = env!("CARGO_BIN_EXE_reprepro");

    // Act
    let out = Command::new(bin)
        .arg(format!("--conf={}", conf.display()))
        .arg("update")
        .output()
        .expect("run update");

    // Assert
    assert!(
        out.status.success(),
        "update failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let pkgs = fs::read_to_string(root.join("dists/trixie-sigmaos/main/binary-amd64/Packages"))
        .expect("read Packages");
    assert!(pkgs.contains("Package: sigmaos-byhash"));
}

#[test]
fn update_verify_release_yes_fails_on_unsigned_remote() {
    // Arrange: VerifyRelease: yes but the remote publishes no signature.
    let root = temp_root("vrq");
    let remote = write_remote(&root, "vrq");
    let conf = write_conf_full(&root, &remote, "Update", "VerifyRelease: yes\n");
    let bin = env!("CARGO_BIN_EXE_reprepro");

    // Act
    let out = Command::new(bin)
        .arg(format!("--conf={}", conf.display()))
        .arg("update")
        .output()
        .expect("run update");

    // Assert
    assert!(
        !out.status.success(),
        "update should fail without a signature"
    );
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("VerifyRelease"), "unexpected stderr: {err}");
}

#[test]
fn update_verify_release_ifpossible_warns_and_continues() {
    // Arrange: same unsigned remote, lenient level must not fail.
    let root = temp_root("vri");
    let remote = write_remote(&root, "vri");
    let conf = write_conf_full(&root, &remote, "Update", "VerifyRelease: ifpossible\n");
    let bin = env!("CARGO_BIN_EXE_reprepro");

    // Act
    let out = Command::new(bin)
        .arg(format!("--conf={}", conf.display()))
        .arg("update")
        .output()
        .expect("run update");

    // Assert
    assert!(
        out.status.success(),
        "ifpossible update failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(root
        .join("dists/trixie-sigmaos/main/binary-amd64/Packages")
        .is_file());
}

#[test]
fn update_check_valid_until_fails_on_expired_release() {
    // Arrange: CheckValidUntil: yes + a Valid-Until in the past.
    let root = temp_root("vu");
    let remote = write_remote(&root, "vu");
    let release_path = remote.join("dists/trixie/Release");
    let mut release = fs::read_to_string(&release_path).expect("read Release");
    release.push_str("Valid-Until: Tue, 01 Jan 1980 00:00:00 UTC\n");
    fs::write(&release_path, release).expect("write Release");
    let conf = write_conf_full(&root, &remote, "Update", "CheckValidUntil: yes\n");
    let bin = env!("CARGO_BIN_EXE_reprepro");

    // Act
    let out = Command::new(bin)
        .arg(format!("--conf={}", conf.display()))
        .arg("update")
        .output()
        .expect("run update");

    // Assert
    assert!(!out.status.success(), "expired Release should fail");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("Valid-Until"), "unexpected stderr: {err}");
}
