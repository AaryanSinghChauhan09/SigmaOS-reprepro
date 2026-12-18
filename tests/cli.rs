// SPDX-License-Identifier: GPL-3.0-or-later
//! Integration tests for sigmaos-reprepro CLI.
//! Pattern: Arrange -> Act -> Assert (AAA).

use std::fs;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_conf(content: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let path = std::env::temp_dir().join(format!("sigmaos_reprepro_{nanos}.conf"));
    fs::write(&path, content).expect("write temp conf");
    path
}

#[test]
fn cli_show_indices_release_and_pool_succeed() {
    // Arrange
    let conf = temp_conf(
        "Origin: SigmaOS\n\
         Label: SigmaOS\n\
         Suite: trixie-sigmaos\n\
         Codename: trixie-sigmaos\n\
         Architectures: amd64 arm64 source\n\
         Components: main\n\
         SignWith: default\n",
    );
    let bin = env!("CARGO_BIN_EXE_reprepro");
    let conf_flag = format!("--conf={}", conf.display());

    // Act
    let show = Command::new(bin)
        .args([&conf_flag, "show"])
        .output()
        .expect("run show");
    let indices = Command::new(bin)
        .args([&conf_flag, "indices"])
        .output()
        .expect("run indices");
    let release = Command::new(bin)
        .args([&conf_flag, "release"])
        .output()
        .expect("run release");
    let pool = Command::new(bin)
        .args(["pool", "main", "sigmaos-base", "sigmaos-base_0.1.0_all.deb"])
        .output()
        .expect("run pool");
    let _ = fs::remove_file(&conf);

    // Assert
    assert!(show.status.success());
    let show_out = String::from_utf8_lossy(&show.stdout);
    assert!(show_out.contains("Codename: trixie-sigmaos"));
    assert!(show_out.contains("Architectures: amd64 arm64 source"));

    assert!(indices.status.success());
    let idx_out = String::from_utf8_lossy(&indices.stdout);
    assert!(idx_out.contains("dists/trixie-sigmaos/main/binary-amd64/Packages"));

    assert!(release.status.success());
    let rel_out = String::from_utf8_lossy(&release.stdout);
    assert!(rel_out.contains("Origin: SigmaOS"));
    assert!(rel_out.contains("Codename: trixie-sigmaos"));

    assert!(pool.status.success());
    assert_eq!(
        String::from_utf8_lossy(&pool.stdout).trim(),
        "pool/main/s/sigmaos-base/sigmaos-base_0.1.0_all.deb"
    );
}

#[test]
fn cli_rejects_unknown_command_and_missing_conf() {
    // Arrange
    let bin = env!("CARGO_BIN_EXE_reprepro");
    let missing = "/tmp/sigmaos-reprepro-does-not-exist-xyz.conf";

    // Act
    let bad_cmd = Command::new(bin)
        .args(["--conf=/dev/null", "bogus"])
        .output()
        .expect("run bogus");
    let no_conf = Command::new(bin)
        .args([&format!("--conf={missing}"), "show"])
        .output()
        .expect("run missing conf");

    // Assert
    assert!(!bad_cmd.status.success());
    assert!(!no_conf.status.success());
}
