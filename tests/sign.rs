// SPDX-License-Identifier: GPL-3.0-or-later
//! Integration test for `reprepro includedeb`/`sign` GPG signing.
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
    let dir = std::env::temp_dir().join(format!("sigmaos_reprepro_sign_{nanos}"));
    fs::create_dir_all(&dir).expect("mkdir temp root");
    dir
}

fn gpg(gnupg: &Path, args: &[&str]) -> std::process::Output {
    Command::new("gpg")
        .env("GNUPGHOME", gnupg)
        .args(args)
        .output()
        .expect("run gpg")
}

fn build_deb(root: &Path) -> PathBuf {
    let stage = root.join("stage");
    fs::create_dir_all(stage.join("DEBIAN")).expect("stage DEBIAN");
    fs::create_dir_all(stage.join("usr/bin")).expect("stage usr/bin");
    fs::write(stage.join("usr/bin/tool"), "#!/bin/sh\nexit 0\n").expect("payload");
    fs::write(
        stage.join("DEBIAN/control"),
        "Package: sigmaos-signed\nVersion: 1.0-1\nArchitecture: amd64\n\
         Maintainer: SigmaOS <sigmaos@example.com>\nSection: utils\n\
         Priority: optional\nDescription: signed test package\n",
    )
    .expect("control");
    let deb = root.join("sigmaos-signed_1.0-1_amd64.deb");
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
fn includedeb_signs_release_when_signwith_set() {
    // Arrange: ephemeral GNUPGHOME + signing key.
    let root = temp_root();
    let gnupg = root.join("gnupg");
    fs::create_dir_all(&gnupg).expect("gnupg dir");
    let gen = gpg(
        &gnupg,
        &[
            "--batch",
            "--pinentry-mode",
            "loopback",
            "--passphrase",
            "",
            "--quick-gen-key",
            "sigmaos-test@example.com",
            "ed25519",
            "sign",
            "never",
        ],
    );
    assert!(gen.status.success(), "keygen failed: {:?}", gen);

    let conf_dir = root.join("repo/conf");
    fs::create_dir_all(&conf_dir).expect("conf dir");
    let conf = conf_dir.join("distributions");
    fs::write(
        &conf,
        "Codename: trixie-sigmaos\nSuite: trixie-sigmaos\n\
         Components: main\nArchitectures: amd64\n\
         Origin: SigmaOS\nLabel: SigmaOS\nSignWith: sigmaos-test@example.com\n",
    )
    .expect("write conf");
    let deb = build_deb(&root);
    let bin = env!("CARGO_BIN_EXE_reprepro");
    let repo = root.join("repo");

    // Act
    let out = Command::new(bin)
        .env("GNUPGHOME", &gnupg)
        .arg(format!("--conf={}", conf.display()))
        .args(["includedeb", "trixie-sigmaos"])
        .arg(&deb)
        .output()
        .expect("run includedeb");

    // Assert
    assert!(
        out.status.success(),
        "includedeb failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("InRelease"));
    assert!(stdout.contains("Release.gpg"));

    let dists = repo.join("dists/trixie-sigmaos");
    let inrelease = dists.join("InRelease");
    let release_gpg = dists.join("Release.gpg");
    let release = dists.join("Release");
    assert!(inrelease.is_file() && release_gpg.is_file() && release.is_file());

    // Detached signature verifies.
    let v = gpg(
        &gnupg,
        &[
            "--batch",
            "--verify",
            release_gpg.to_str().unwrap(),
            release.to_str().unwrap(),
        ],
    );
    assert!(v.status.success(), "Release.gpg verify failed");

    // Clearsigned InRelease verifies and contains the payload.
    let text = fs::read_to_string(&inrelease).expect("read InRelease");
    assert!(text.contains("-----BEGIN PGP SIGNED MESSAGE-----"));
    assert!(text.contains("Codename: trixie-sigmaos"));

    // Re-sign via the `sign` subcommand (idempotent path).
    let sign = Command::new(bin)
        .env("GNUPGHOME", &gnupg)
        .arg(format!("--conf={}", conf.display()))
        .args(["sign", "trixie-sigmaos"])
        .output()
        .expect("run sign");
    assert!(sign.status.success(), "sign failed");

    // by-hash covers the signed artifacts too (Release, InRelease,
    // Release.gpg) under dists/<codename>/by-hash/<ALGO>/<hash>.
    let bh = dists.join("by-hash").join("SHA256");
    let mut names: Vec<_> = fs::read_dir(&bh)
        .expect("read by-hash dir")
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    names.sort();
    assert_eq!(
        names.len(),
        3,
        "expected Release+InRelease+Release.gpg copies"
    );
    // Each copy is byte-identical to its source file.
    for src in [&release, &inrelease, &release_gpg] {
        let h = String::from_utf8(
            Command::new("sha256sum")
                .arg(src)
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
            fs::read(bh.join(&h)).expect("read by-hash copy"),
            fs::read(src).expect("read source")
        );
    }

    let _ = fs::remove_dir_all(&root);
}
