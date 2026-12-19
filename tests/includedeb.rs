// SPDX-License-Identifier: GPL-3.0-or-later
//! Integration tests for `reprepro includedeb`.
//! Pattern: Arrange -> Act -> Assert (AAA).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_root() -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("sigmaos_reprepro_inc_{nanos}"));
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

fn write_conf(root: &Path) -> PathBuf {
    let conf_dir = root.join("conf");
    fs::create_dir_all(&conf_dir).expect("conf dir");
    let conf = conf_dir.join("distributions");
    fs::write(
        &conf,
        "Codename: trixie-sigmaos\nSuite: trixie-sigmaos\n\
         Components: main\nArchitectures: amd64 arm64\n\
         Origin: SigmaOS\nLabel: SigmaOS\n",
    )
    .expect("write conf");
    conf
}

#[test]
fn includedeb_places_deb_and_writes_packages_index() {
    // Arrange
    let root = temp_root();
    let conf = write_conf(&root);
    let deb = build_deb(&root, "sigmaos-foo", "1.0-1", "amd64");
    let all_deb = build_deb(&root, "sigmaos-bar", "2.0-1", "all");
    let bin = env!("CARGO_BIN_EXE_reprepro");

    // Act
    let out = Command::new(bin)
        .arg(format!("--conf={}", conf.display()))
        .args(["includedeb", "trixie-sigmaos"])
        .arg(&deb)
        .arg(&all_deb)
        .output()
        .expect("run includedeb");

    // Assert
    assert!(
        out.status.success(),
        "includedeb failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("dists/trixie-sigmaos/main/binary-amd64/Packages"));
    assert!(stdout.contains("dists/trixie-sigmaos/main/binary-arm64/Packages"));

    // pool layout: pool/main/<prefix>/<source>/<file>
    let pool_deb = root.join("pool/main/s/sigmaos-foo/sigmaos-foo_1.0-1_amd64.deb");
    assert!(
        pool_deb.is_file(),
        "pool deb missing: {}",
        pool_deb.display()
    );

    // amd64 index contains both debs (amd64 + arch:all)
    let pkgs = fs::read_to_string(root.join("dists/trixie-sigmaos/main/binary-amd64/Packages"))
        .expect("read Packages");
    assert!(pkgs.contains("Package: sigmaos-foo"));
    assert!(pkgs.contains("Package: sigmaos-bar"));
    assert!(pkgs.contains("Filename: pool/main/s/sigmaos-foo/sigmaos-foo_1.0-1_amd64.deb"));
    assert!(pkgs.contains("MD5sum: "));
    assert!(pkgs.contains("SHA256: "));
    assert!(root
        .join("dists/trixie-sigmaos/main/binary-amd64/Packages.gz")
        .is_file());

    // by-hash/ copies exist for Packages and Packages.gz under each algo.
    let by_hash = root.join("dists/trixie-sigmaos/main/binary-amd64/by-hash");
    for algo in ["MD5", "SHA1", "SHA256"] {
        let dir = by_hash.join(algo);
        let entries: Vec<_> = fs::read_dir(&dir)
            .unwrap_or_else(|e| panic!("read {dir:?}: {e}"))
            .collect();
        assert_eq!(
            entries.len(),
            2,
            "{algo} should hold Packages + Packages.gz"
        );
    }
    // by-hash copy content matches the index it names: the SHA256 dir
    // holds one entry per index file, named by content hash.
    let sha_dir = by_hash.join("SHA256");
    let plain_path = root.join("dists/trixie-sigmaos/main/binary-amd64/Packages");
    let hash = String::from_utf8(
        std::process::Command::new("sha256sum")
            .arg(&plain_path)
            .output()
            .expect("sha256sum")
            .stdout,
    )
    .expect("utf8")
    .split_whitespace()
    .next()
    .unwrap()
    .to_string();
    let copied = fs::read(sha_dir.join(&hash)).expect("read by-hash Packages copy");
    assert_eq!(copied, fs::read(&plain_path).expect("read Packages"));

    // Release file with checksum sections over the generated indices.
    let release =
        fs::read_to_string(root.join("dists/trixie-sigmaos/Release")).expect("read Release");
    assert!(release.contains("Codename: trixie-sigmaos"));
    assert!(release.contains("MD5Sum:\n "));
    assert!(release.contains("SHA256:\n "));
    assert!(release.contains("main/binary-amd64/Packages.gz"));
    assert!(release.contains("main/binary-arm64/Packages"));
    // The Release file must not checksum itself.
    assert!(!release.contains(" Release\n"));

    // Release-level by-hash copies exist under dists/<codename>/by-hash.
    let rel_by_hash = root.join("dists/trixie-sigmaos/by-hash");
    for algo in ["MD5", "SHA1", "SHA256"] {
        let dir = rel_by_hash.join(algo);
        assert!(dir.is_dir(), "missing {algo} by-hash dir");
        assert!(fs::read_dir(&dir)
            .expect("read by-hash dir")
            .next()
            .is_some());
    }
    // A by-hash copy of Release is byte-identical to Release.
    let rel_sha = rel_by_hash.join("SHA256");
    let rel_hash = String::from_utf8(
        std::process::Command::new("sha256sum")
            .arg(root.join("dists/trixie-sigmaos/Release"))
            .output()
            .expect("sha256sum")
            .stdout,
    )
    .expect("utf8")
    .split_whitespace()
    .next()
    .unwrap()
    .to_string();
    assert_eq!(
        fs::read(rel_sha.join(&rel_hash)).expect("read Release by-hash copy"),
        fs::read(root.join("dists/trixie-sigmaos/Release")).expect("read Release")
    );

    // arm64 index contains only the arch:all deb
    let pkgs_arm = fs::read_to_string(root.join("dists/trixie-sigmaos/main/binary-arm64/Packages"))
        .expect("read arm64 Packages");
    assert!(!pkgs_arm.contains("Package: sigmaos-foo"));
    assert!(pkgs_arm.contains("Package: sigmaos-bar"));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn includedeb_rejects_wrong_arch_and_multi_component() {
    // Arrange
    let root = temp_root();
    let conf = write_conf(&root);
    let i386_deb = build_deb(&root, "sigmaos-i386", "1.0-1", "i386");
    let bin = env!("CARGO_BIN_EXE_reprepro");

    // Act + Assert: i386 not in Architectures
    let out = Command::new(bin)
        .arg(format!("--conf={}", conf.display()))
        .args(["includedeb", "trixie-sigmaos"])
        .arg(&i386_deb)
        .output()
        .expect("run includedeb");
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("architecture not served"));

    // Multi-component conf without -C must fail with a guess hint.
    let conf2_dir = root.join("repo2/conf");
    fs::create_dir_all(&conf2_dir).expect("conf2 dir");
    let conf2 = conf2_dir.join("distributions");
    fs::write(
        &conf2,
        "Codename: trixie-sigmaos\nComponents: main contrib\nArchitectures: amd64\n",
    )
    .expect("write conf2");
    let amd_deb = build_deb(&root, "sigmaos-multi", "1.0-1", "amd64");
    let out2 = Command::new(bin)
        .arg(format!("--conf={}", conf2.display()))
        .args(["includedeb", "trixie-sigmaos"])
        .arg(&amd_deb)
        .output()
        .expect("run includedeb 2");
    assert!(!out2.status.success());
    assert!(String::from_utf8_lossy(&out2.stderr).contains("use -C"));

    // With -C it succeeds into the forced component.
    let out3 = Command::new(bin)
        .arg(format!("--conf={}", conf2.display()))
        .args(["-C", "contrib", "includedeb", "trixie-sigmaos"])
        .arg(&amd_deb)
        .output()
        .expect("run includedeb 3");
    assert!(
        out3.status.success(),
        "-C include failed: {}",
        String::from_utf8_lossy(&out3.stderr)
    );
    assert!(root
        .join("repo2/pool/contrib/s/sigmaos-multi/sigmaos-multi_1.0-1_amd64.deb")
        .is_file());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn includedeb_basedir_mode_matches_reprepro_layout() {
    // Arrange: repo root with conf/distributions, invoke via -b like
    // `reprepro -b REPO includedeb SUITE deb`.
    let root = temp_root();
    let conf = write_conf(&root);
    let deb = build_deb(&root, "sigmaos-baz", "3.0-1", "amd64");
    let bin = env!("CARGO_BIN_EXE_reprepro");

    // Act
    let out = Command::new(bin)
        .args(["-b"])
        .arg(&root)
        .args(["includedeb", "trixie-sigmaos"])
        .arg(&deb)
        .output()
        .expect("run includedeb -b");

    // Assert
    assert!(
        out.status.success(),
        "includedeb -b failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(root
        .join("pool/main/s/sigmaos-baz/sigmaos-baz_3.0-1_amd64.deb")
        .is_file());
    let pkgs = fs::read_to_string(root.join("dists/trixie-sigmaos/main/binary-amd64/Packages"))
        .expect("read Packages");
    assert!(pkgs.contains("Package: sigmaos-baz"));
    let _ = conf;
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn includedeb_uses_override_file_for_component() {
    // Arrange: multi-component conf + conf/override mapping the package
    // to contrib — no -C needed.
    let root = temp_root();
    let conf_dir = root.join("conf");
    fs::create_dir_all(&conf_dir).expect("conf dir");
    let conf = conf_dir.join("distributions");
    fs::write(
        &conf,
        "Codename: trixie-sigmaos\nComponents: main contrib\nArchitectures: amd64\n",
    )
    .expect("write conf");
    fs::write(
        conf_dir.join("override"),
        "Package: sigmaos-ovr\nComponent: contrib\n\n",
    )
    .expect("write override");
    let deb = build_deb(&root, "sigmaos-ovr", "1.0-1", "amd64");
    let unmapped = build_deb(&root, "sigmaos-noovr", "1.0-1", "amd64");
    let bin = env!("CARGO_BIN_EXE_reprepro");

    // Act: override-mapped deb succeeds without -C.
    let out = Command::new(bin)
        .arg(format!("--conf={}", conf.display()))
        .args(["includedeb", "trixie-sigmaos"])
        .arg(&deb)
        .output()
        .expect("run includedeb");

    // Assert
    assert!(
        out.status.success(),
        "override include failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(root
        .join("pool/contrib/s/sigmaos-ovr/sigmaos-ovr_1.0-1_amd64.deb")
        .is_file());
    assert!(root
        .join("dists/trixie-sigmaos/contrib/binary-amd64/Packages")
        .is_file());

    // Unmapped package still fails with the -C hint.
    let out2 = Command::new(bin)
        .arg(format!("--conf={}", conf.display()))
        .args(["includedeb", "trixie-sigmaos"])
        .arg(&unmapped)
        .output()
        .expect("run includedeb unmapped");
    assert!(!out2.status.success());
    assert!(String::from_utf8_lossy(&out2.stderr).contains("use -C"));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn includedeb_writes_pdiff_on_index_change() {
    // Arrange
    let root = temp_root();
    let conf = write_conf(&root);
    let deb1 = build_deb(&root, "sigmaos-pd1", "1.0-1", "amd64");
    let bin = env!("CARGO_BIN_EXE_reprepro");
    let idx_dir = root.join("dists/trixie-sigmaos/main/binary-amd64");

    // Act 1: first include — no predecessor, so no pdiff.
    let out = Command::new(bin)
        .arg(format!("--conf={}", conf.display()))
        .args(["includedeb", "trixie-sigmaos"])
        .arg(&deb1)
        .output()
        .expect("run includedeb 1");
    assert!(out.status.success());
    assert!(!idx_dir.join("Packages.diff.gz").exists());

    // Act 2: second include changes the index → Packages.diff.gz appears.
    let deb2 = build_deb(&root, "sigmaos-pd2", "1.0-1", "amd64");
    let out = Command::new(bin)
        .arg(format!("--conf={}", conf.display()))
        .args(["includedeb", "trixie-sigmaos"])
        .arg(&deb2)
        .output()
        .expect("run includedeb 2");
    assert!(out.status.success());
    let diff_gz = idx_dir.join("Packages.diff.gz");
    assert!(diff_gz.is_file(), "Packages.diff.gz missing");

    // Assert: gzipped unified diff with a//b labels and new stanza.
    let zcat = Command::new("zcat").arg(&diff_gz).output().expect("zcat");
    assert!(zcat.status.success());
    let diff = String::from_utf8_lossy(&zcat.stdout);
    assert!(diff.contains("--- a/Packages"));
    assert!(diff.contains("+++ b/Packages"));
    assert!(diff.contains("Package: sigmaos-pd2"));

    // Act 3: identical re-include → stale pdiff removed.
    let out = Command::new(bin)
        .arg(format!("--conf={}", conf.display()))
        .args(["includedeb", "trixie-sigmaos"])
        .arg(&deb2)
        .output()
        .expect("run includedeb 3");
    assert!(out.status.success());
    assert!(!diff_gz.exists(), "stale Packages.diff.gz not removed");

    let _ = fs::remove_dir_all(&root);
}
