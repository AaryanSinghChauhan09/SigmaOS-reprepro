// SPDX-License-Identifier: GPL-3.0-or-later
//! End-to-end `includedsc` test: a fixture `.dsc` + payload files are
//! ingested into `pool/` and a `Sources` index is regenerated.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_reprepro"))
}

fn md5sum(path: &Path) -> String {
    let out = Command::new("md5sum").arg(path).output().expect("md5sum");
    String::from_utf8(out.stdout)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .to_string()
}

fn write_conf(root: &Path) -> PathBuf {
    let conf = root.join("reprepro.conf");
    fs::write(
        &conf,
        "Codename: trixie-sigmaos\n\
         Components: main\n\
         Architectures: amd64 arm64\n",
    )
    .unwrap();
    conf
}

fn run(root: &Path, conf: &Path, args: &[&str]) -> std::process::Output {
    Command::new(bin())
        .current_dir(root)
        .arg(format!("--conf={}", conf.display()))
        .args(args)
        .output()
        .expect("run reprepro")
}

#[test]
fn includedsc_ingests_dsc_and_regenerates_sources() {
    let root = std::env::temp_dir().join(format!("sigmaos_reprepro_sc_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    let conf = write_conf(&root);

    // Fixture source package: .dsc + orig tarball + debian tarball.
    let srcdir = root.join("srcpkg");
    fs::create_dir_all(&srcdir).unwrap();
    let orig = srcdir.join("sigmaos-test_1.0.orig.tar.gz");
    let debian = srcdir.join("sigmaos-test_1.0.debian.tar.xz");
    fs::write(&orig, b"orig tarball bytes").unwrap();
    fs::write(&debian, b"debian tarball bytes").unwrap();
    let dsc = srcdir.join("sigmaos-test_1.0.dsc");
    fs::write(
        &dsc,
        format!(
            "Format: 3.0 (quilt)\n\
             Source: sigmaos-test\n\
             Binary: sigmaos-test\n\
             Architecture: all\n\
             Version: 1.0-1\n\
             Maintainer: SigmaOS <sigmaos@example.com>\n\
             Files:\n \
              {} {} sigmaos-test_1.0.debian.tar.xz\n \
              {} {} sigmaos-test_1.0.orig.tar.gz\n\n",
            md5sum(&debian),
            fs::metadata(&debian).unwrap().len(),
            md5sum(&orig),
            fs::metadata(&orig).unwrap().len(),
        ),
    )
    .unwrap();

    let out = run(
        &root,
        &conf,
        &["includedsc", "trixie-sigmaos", dsc.to_str().unwrap()],
    );
    assert!(
        out.status.success(),
        "includedsc failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("dists/trixie-sigmaos/main/source/Sources"));

    // Pool layout: .dsc + both payload files under the source dir.
    let pool = root.join("pool/main/s/sigmaos-test");
    for f in [
        "sigmaos-test_1.0.dsc",
        "sigmaos-test_1.0.orig.tar.gz",
        "sigmaos-test_1.0.debian.tar.xz",
    ] {
        assert!(pool.join(f).is_file(), "missing pool file {f}");
    }

    // Sources index contains the stanza + Directory field.
    let sources = fs::read_to_string(root.join("dists/trixie-sigmaos/main/source/Sources"))
        .expect("read Sources");
    assert!(sources.contains("Source: sigmaos-test"));
    assert!(sources.contains("Version: 1.0-1"));
    assert!(sources.contains("Files:"));
    assert!(sources.contains("Directory: pool/main/s/sigmaos-test"));
    assert!(root
        .join("dists/trixie-sigmaos/main/source/Sources.gz")
        .is_file());

    // by-hash copies under source/.
    let bh = root.join("dists/trixie-sigmaos/main/source/by-hash/SHA256");
    assert!(bh.is_dir());
    assert!(fs::read_dir(&bh).unwrap().count() >= 2);

    // Release checksums cover the Sources indices.
    let release =
        fs::read_to_string(root.join("dists/trixie-sigmaos/Release")).expect("read Release");
    assert!(release.contains("main/source/Sources.gz"));
    assert!(release.contains("main/source/Sources"));

    // Re-running includedsc is idempotent (indices regenerate cleanly).
    let out2 = run(
        &root,
        &conf,
        &["includedsc", "trixie-sigmaos", dsc.to_str().unwrap()],
    );
    assert!(out2.status.success());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn includedsc_rejects_md5_mismatch() {
    let root = std::env::temp_dir().join(format!("sigmaos_reprepro_scbad_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    let conf = write_conf(&root);

    let srcdir = root.join("srcpkg");
    fs::create_dir_all(&srcdir).unwrap();
    let orig = srcdir.join("bad_1.0.orig.tar.gz");
    fs::write(&orig, b"payload").unwrap();
    let dsc = srcdir.join("bad_1.0.dsc");
    fs::write(
        &dsc,
        format!(
            "Format: 3.0 (quilt)\nSource: bad\nVersion: 1.0-1\n\
             Maintainer: SigmaOS <sigmaos@example.com>\n\
             Files:\n  {} {} bad_1.0.orig.tar.gz\n\n",
            "0".repeat(32),
            fs::metadata(&orig).unwrap().len(),
        ),
    )
    .unwrap();

    let out = run(
        &root,
        &conf,
        &["includedsc", "trixie-sigmaos", dsc.to_str().unwrap()],
    );
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("md5 mismatch"));

    let _ = fs::remove_dir_all(&root);
}

fn build_deb(dir: &Path, pkg: &str, version: &str, arch: &str) -> PathBuf {
    let stage = dir.join(format!("{pkg}-build"));
    fs::create_dir_all(stage.join("DEBIAN")).unwrap();
    fs::write(
        stage.join("DEBIAN/control"),
        format!(
            "Package: {pkg}\nVersion: {version}\nArchitecture: {arch}\n\
             Maintainer: SigmaOS <sigmaos@example.com>\nDescription: test pkg\n"
        ),
    )
    .unwrap();
    fs::write(stage.join("usr-file"), b"data").unwrap();
    let deb = dir.join(format!("{pkg}_{version}_{arch}.deb"));
    let st = Command::new("dpkg-deb")
        .args(["--build", "--root-owner-group"])
        .arg(&stage)
        .arg(&deb)
        .output()
        .expect("dpkg-deb");
    assert!(st.status.success());
    deb
}

#[test]
fn includechanges_ingests_full_upload_set() {
    let root = std::env::temp_dir().join(format!("sigmaos_reprepro_ch_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    let conf = write_conf(&root);

    // Build a real .deb and a matching .dsc + .changes upload set.
    let up = root.join("upload");
    fs::create_dir_all(&up).unwrap();
    let deb = build_deb(&up, "sigmaos-ch", "2.0-1", "amd64");
    let orig = up.join("sigmaos-ch_2.0.orig.tar.gz");
    fs::write(&orig, b"orig").unwrap();
    let dsc = up.join("sigmaos-ch_2.0.dsc");
    fs::write(
        &dsc,
        format!(
            "Format: 3.0 (quilt)\nSource: sigmaos-ch\nVersion: 2.0-1\n\
             Maintainer: SigmaOS <sigmaos@example.com>\n\
             Files:\n  {} {} sigmaos-ch_2.0.orig.tar.gz\n\n",
            md5sum(&orig),
            fs::metadata(&orig).unwrap().len(),
        ),
    )
    .unwrap();
    let changes = up.join("sigmaos-ch_2.0_amd64.changes");
    fs::write(
        &changes,
        format!(
            "Format: 1.8\nSource: sigmaos-ch\nVersion: 2.0-1\n\
             Maintainer: SigmaOS <sigmaos@example.com>\n\
             Files:\n \
              {} {} sigmaos-ch_2.0.dsc\n \
              {} {} sigmaos-ch_2.0.orig.tar.gz\n \
              {} {} {}\n\n",
            md5sum(&dsc),
            fs::metadata(&dsc).unwrap().len(),
            md5sum(&orig),
            fs::metadata(&orig).unwrap().len(),
            md5sum(&deb),
            fs::metadata(&deb).unwrap().len(),
            deb.file_name().unwrap().to_string_lossy(),
        ),
    )
    .unwrap();

    let out = run(
        &root,
        &conf,
        &[
            "includechanges",
            "trixie-sigmaos",
            changes.to_str().unwrap(),
        ],
    );
    assert!(
        out.status.success(),
        "includechanges failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("binary-amd64/Packages"));
    assert!(stdout.contains("source/Sources"));

    // Pool contains the full upload set under the source dir.
    let pool = root.join("pool/main/s/sigmaos-ch");
    for f in [
        "sigmaos-ch_2.0_amd64.changes",
        "sigmaos-ch_2.0.dsc",
        "sigmaos-ch_2.0.orig.tar.gz",
        "sigmaos-ch_2.0-1_amd64.deb",
    ] {
        assert!(pool.join(f).is_file(), "missing pool file {f}");
    }

    // Packages index lists the binary package.
    let pkgs = fs::read_to_string(root.join("dists/trixie-sigmaos/main/binary-amd64/Packages"))
        .expect("read Packages");
    assert!(pkgs.contains("Package: sigmaos-ch"));

    // Sources index lists the source package.
    let sources = fs::read_to_string(root.join("dists/trixie-sigmaos/main/source/Sources"))
        .expect("read Sources");
    assert!(sources.contains("Source: sigmaos-ch"));

    let _ = fs::remove_dir_all(&root);
}
