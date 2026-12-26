// SPDX-License-Identifier: GPL-3.0-or-later
#![forbid(unsafe_code)]

use std::fs;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

#[test]
fn cli_show_indices_json_and_version_aaa() {
    // Arrange
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let conf = std::env::temp_dir().join(format!("sigmaos-reprepro-{nanos}.conf"));
    fs::write(
        &conf,
        "Codename: trixie-sigmaos\nSuite: trixie-sigmaos\nComponents: main\nArchitectures: amd64\n",
    )
    .unwrap();
    let bin = env!("CARGO_BIN_EXE_reprepro");

    // Act
    let ver = Command::new(bin).arg("--version").output().unwrap();
    let show = Command::new(bin)
        .args([
            format!("--conf={}", conf.display()),
            "--json".into(),
            "show".into(),
        ])
        .output()
        .unwrap();
    let idx = Command::new(bin)
        .args([
            format!("--conf={}", conf.display()),
            "--json".into(),
            "indices".into(),
        ])
        .output()
        .unwrap();
    let _ = fs::remove_file(&conf);

    // Assert
    assert!(ver.status.success());
    assert!(String::from_utf8_lossy(&ver.stdout).contains("sigmaos-reprepro"));
    assert!(show.status.success());
    assert!(String::from_utf8_lossy(&show.stdout).contains("\"codename\":\"trixie-sigmaos\""));
    assert!(idx.status.success());
    assert!(String::from_utf8_lossy(&idx.stdout).contains("\"indices\":["));
}
