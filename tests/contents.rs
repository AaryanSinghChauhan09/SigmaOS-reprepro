// SPDX-License-Identifier: GPL-3.0-or-later
//! Integration test for `Contents-<arch>` index generation.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_root() -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("sigmaos_reprepro_ct_{nanos}"));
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
    assert!(st.success());
    deb
}

#[test]
fn includedeb_writes_contents_index_when_enabled() {
    // Arrange
    let root = temp_root();
    let conf_dir = root.join("conf");
    fs::create_dir_all(&conf_dir).expect("conf dir");
    let conf = conf_dir.join("distributions");
    fs::write(
        &conf,
        "Codename: trixie-sigmaos\nSuite: trixie-sigmaos\n\
         Components: main\nArchitectures: amd64 arm64\n\
         Origin: SigmaOS\nLabel: SigmaOS\nContents: Contents\n",
    )
    .expect("write conf");
    let deb = build_deb(&root, "sigmaos-foo", "1.0-1", "amd64");
    let bin = env!("CARGO_BIN_EXE_reprepro");

    // Act
    let out = Command::new(bin)
        .arg(format!("--conf={}", conf.display()))
        .args(["includedeb", "trixie-sigmaos", deb.to_str().unwrap()])
        .output()
        .expect("run reprepro");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("Contents-amd64.gz"));

    // Assert: Contents-amd64.gz maps payload paths to section/pkg.
    let contents_gz = root.join("dists/trixie-sigmaos/main/binary-amd64/Contents-amd64.gz");
    assert!(contents_gz.is_file());
    let listing = Command::new("zcat")
        .arg(&contents_gz)
        .output()
        .expect("zcat");
    let text = String::from_utf8_lossy(&listing.stdout);
    assert!(text.contains("usr/bin/tool"), "contents: {text}");
    assert!(text.contains("utils/sigmaos-foo"), "contents: {text}");

    // Release checksums cover the Contents index.
    let release = fs::read_to_string(root.join("dists/trixie-sigmaos/Release")).unwrap();
    assert!(release.contains("Contents-amd64.gz"));

    // No Contents index for archs without debs matching? arm64 gets one
    // too (arch:all debs aside, an empty-but-valid table is fine) —
    // actually amd64-only deb means arm64 table is empty; reprepro
    // still writes the file. Just assert amd64 exists.

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn includedeb_skips_contents_when_not_configured() {
    // Arrange — same as includedeb.rs conf (no Contents: line).
    let root = temp_root();
    let conf_dir = root.join("conf");
    fs::create_dir_all(&conf_dir).expect("conf dir");
    let conf = conf_dir.join("distributions");
    fs::write(
        &conf,
        "Codename: trixie-sigmaos\nSuite: trixie-sigmaos\n\
         Components: main\nArchitectures: amd64\n\
         Origin: SigmaOS\nLabel: SigmaOS\n",
    )
    .expect("write conf");
    let deb = build_deb(&root, "sigmaos-foo", "1.0-1", "amd64");
    let bin = env!("CARGO_BIN_EXE_reprepro");

    // Act
    let out = Command::new(bin)
        .arg(format!("--conf={}", conf.display()))
        .args(["includedeb", "trixie-sigmaos", deb.to_str().unwrap()])
        .output()
        .expect("run reprepro");
    assert!(out.status.success());

    // Assert: no Contents index anywhere.
    assert!(!root
        .join("dists/trixie-sigmaos/main/binary-amd64/Contents-amd64.gz")
        .exists());

    let _ = fs::remove_dir_all(&root);
}
