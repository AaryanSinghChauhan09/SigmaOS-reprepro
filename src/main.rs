// SPDX-License-Identifier: GPL-3.0-or-later
#![forbid(unsafe_code)]
//! reprepro — repository configuration and layout inspection.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use sigmaos_reprepro::includedeb::{include_debs, release_byhash, sign_release, IncludeOpts};
use sigmaos_reprepro::includedsc::{include_changes, include_dscs};
use sigmaos_reprepro::update;
use sigmaos_reprepro::{index_paths, parse_conf, pool_path, render_release_header};

const USAGE: &str = "usage: reprepro [options] <command> [args]\n\
\x20  show [FILE]           parse reprepro.conf and print a summary\n\
\x20  indices [FILE]        list every index path the repo should contain\n\
\x20  release [FILE]        render the Release header fields\n\
\x20  pool COMPONENT NAME FILE   print the pool/ path for a package file\n\
\x20  includedeb [opts] CODEBIENAME DEB...\n\
\x20      copy DEBs into pool/ and regenerate Packages indices\n\
\x20  includedsc [opts] CODEBIENAME DSC...\n\
\x20      copy .dsc + referenced files into pool/ and regenerate Sources indices\n\
\x20  includechanges [opts] CODEBIENAME CHANGES...\n\
\x20      copy .changes + referenced files into pool/ and regenerate indices\n\
\x20  sign CODEBIENAME       (re)sign dists/<codename>/Release\n\
\x20  update [CODEBIENAME]   fetch [Update]/[Pull] stanza sources into\n\
\x20                        pool/ and regenerate indices\n\
\x20  pull [CODEBIENAME]     alias for update (Pull: is the modern\n\
\x20                        spelling of Update: in reprepro.conf)\n\
\x20options:\n\
\x20      --conf=FILE       reprepro.conf path (default reprepro.conf)\n\
\x20  -b, --basedir=DIR     repository basedir; conf defaults to\n\
\x20                        DIR/conf/distributions (reprepro layout)\n\
\x20  -C, --component=NAME  force the component for includedeb\n\
\x20  -A, --arch=ARCH       restrict includedeb to one architecture\n\
\x20      --json            emit JSON output (show/indices)\n\
\x20      --dry-run         validate config/targets without modifying repo\n\
\x20  -V, --version         print version\n\
\x20  -h, --help            this help\n";

fn json_esc(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

fn load(path: &PathBuf) -> Result<sigmaos_reprepro::Conf, String> {
    let text =
        fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    parse_conf(&text).map_err(|e| format!("{}: {e}", path.display()))
}

fn main() -> ExitCode {
    let mut conf_path = PathBuf::from("reprepro.conf");
    let mut conf_explicit = false;
    let mut basedir: Option<PathBuf> = None;
    let mut component: Option<String> = None;
    let mut arch: Option<String> = None;
    let mut json = false;
    let mut dry_run = false;
    let mut args: Vec<String> = Vec::new();
    let mut it = env::args().skip(1).peekable();
    while let Some(a) = it.next() {
        if let Some(v) = a.strip_prefix("--conf=") {
            conf_path = PathBuf::from(v);
            conf_explicit = true;
        } else if a == "--conf" {
            conf_path = PathBuf::from(it.next().unwrap_or_default());
            conf_explicit = true;
        } else if let Some(v) = a.strip_prefix("--basedir=") {
            basedir = Some(PathBuf::from(v));
        } else if a == "--basedir" || a == "-b" {
            basedir = it.next().map(PathBuf::from);
        } else if let Some(v) = a.strip_prefix("--component=") {
            component = Some(v.to_string());
        } else if a == "--component" || a == "-C" {
            component = it.next();
        } else if let Some(v) = a.strip_prefix("--arch=") {
            arch = Some(v.to_string());
        } else if a == "--arch" || a == "-A" {
            arch = it.next();
        } else if a == "--json" {
            json = true;
        } else if a == "--dry-run" {
            dry_run = true;
        } else if a == "--version" || a == "-V" {
            println!("sigmaos-reprepro {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        } else {
            args.push(a);
        }
    }
    if let Some(dir) = basedir {
        if !conf_explicit {
            let dists_conf = dir.join("conf").join("distributions");
            conf_path = if dists_conf.is_file() {
                dists_conf
            } else {
                dir.join("reprepro.conf")
            };
        }
    }
    if args.iter().any(|a| a == "-h" || a == "--help") || args.is_empty() {
        eprint!("{USAGE}");
        return ExitCode::from(if args.is_empty() { 2 } else { 0 });
    }

    if args[0] == "update" || args[0] == "pull" {
        let filter = args.get(1).map(String::as_str);
        let conf = match load(&conf_path) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("reprepro: {e}");
                return ExitCode::from(1);
            }
        };
        if conf.update_stanzas.is_empty() && conf.pull_stanzas.is_empty() {
            eprintln!("reprepro: conf has no Update:/Pull: stanzas");
            return ExitCode::from(1);
        }
        return match update::run_update(&conf_path, &conf, filter) {
            Ok(paths) => {
                for p in paths {
                    println!("{p}");
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("reprepro: {e}");
                ExitCode::from(1)
            }
        };
    }

    if args[0] == "includedeb" {
        let rest = &args[1..];
        if rest.len() < 2 {
            eprintln!("reprepro: includedeb requires CODEBIENAME DEB...");
            eprint!("{USAGE}");
            return ExitCode::from(2);
        }
        let codename = &rest[0];
        let debs: Vec<PathBuf> = rest[1..].iter().map(PathBuf::from).collect();
        let conf = match load(&conf_path) {
            Ok(mut c) => {
                // The conf may be a single-distribution file; ensure the
                // requested codename matches what it declares.
                if c.codename != *codename && !c.codename.is_empty() {
                    eprintln!(
                        "reprepro: conf Codename {:?} does not match {codename:?}",
                        c.codename
                    );
                    return ExitCode::from(1);
                }
                if c.codename.is_empty() {
                    c.codename = codename.clone();
                }
                c
            }
            Err(e) => {
                eprintln!("reprepro: {e}");
                return ExitCode::from(1);
            }
        };
        let opts = IncludeOpts { component, arch };
        return match include_debs(&conf_path, &conf, &debs, &opts) {
            Ok(paths) => {
                for p in paths {
                    println!("{p}");
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("reprepro: {e}");
                ExitCode::from(1)
            }
        };
    }

    if args[0] == "includedsc" {
        let rest = &args[1..];
        if rest.len() < 2 {
            eprintln!("reprepro: includedsc requires CODEBIENAME DSC...");
            eprint!("{USAGE}");
            return ExitCode::from(2);
        }
        let codename = &rest[0];
        let dscs: Vec<PathBuf> = rest[1..].iter().map(PathBuf::from).collect();
        let conf = match load(&conf_path) {
            Ok(mut c) => {
                if c.codename != *codename && !c.codename.is_empty() {
                    eprintln!(
                        "reprepro: conf Codename {:?} does not match {codename:?}",
                        c.codename
                    );
                    return ExitCode::from(1);
                }
                if c.codename.is_empty() {
                    c.codename = codename.clone();
                }
                c
            }
            Err(e) => {
                eprintln!("reprepro: {e}");
                return ExitCode::from(1);
            }
        };
        let opts = IncludeOpts {
            component,
            arch: None,
        };
        return match include_dscs(&conf_path, &conf, &dscs, &opts) {
            Ok(paths) => {
                for p in paths {
                    println!("{p}");
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("reprepro: {e}");
                ExitCode::from(1)
            }
        };
    }

    if args[0] == "includechanges" {
        let rest = &args[1..];
        if rest.len() < 2 {
            eprintln!("reprepro: includechanges requires CODEBIENAME CHANGES...");
            eprint!("{USAGE}");
            return ExitCode::from(2);
        }
        let codename = &rest[0];
        let changes: Vec<PathBuf> = rest[1..].iter().map(PathBuf::from).collect();
        let conf = match load(&conf_path) {
            Ok(mut c) => {
                if c.codename != *codename && !c.codename.is_empty() {
                    eprintln!(
                        "reprepro: conf Codename {:?} does not match {codename:?}",
                        c.codename
                    );
                    return ExitCode::from(1);
                }
                if c.codename.is_empty() {
                    c.codename = codename.clone();
                }
                c
            }
            Err(e) => {
                eprintln!("reprepro: {e}");
                return ExitCode::from(1);
            }
        };
        let opts = IncludeOpts {
            component,
            arch: None,
        };
        return match include_changes(&conf_path, &conf, &changes, &opts) {
            Ok(paths) => {
                for p in paths {
                    println!("{p}");
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("reprepro: {e}");
                ExitCode::from(1)
            }
        };
    }

    if args[0] == "sign" {
        let rest = &args[1..];
        if rest.len() != 1 {
            eprintln!("reprepro: sign requires CODEBIENAME");
            eprint!("{USAGE}");
            return ExitCode::from(2);
        }
        let conf = match load(&conf_path) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("reprepro: {e}");
                return ExitCode::from(1);
            }
        };
        if conf.sign_with.is_empty() {
            eprintln!("reprepro: conf has no SignWith keys");
            return ExitCode::from(1);
        }
        let root = conf_path
            .parent()
            .map(|p| {
                if p.file_name().is_some_and(|n| n == "conf") {
                    p.parent().unwrap_or(p).to_path_buf()
                } else {
                    p.to_path_buf()
                }
            })
            .unwrap_or_else(|| PathBuf::from("."));
        return match sign_release(&root, &conf).and_then(|mut v| {
            v.extend(release_byhash(&root, &conf)?);
            Ok(v)
        }) {
            Ok(paths) => {
                for p in paths {
                    println!("{p}");
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("reprepro: {e}");
                ExitCode::from(1)
            }
        };
    }

    match args[0].as_str() {
        "pool" => {
            if args.len() < 4 {
                eprintln!("reprepro: pool requires COMPONENT NAME FILE");
                return ExitCode::from(2);
            }
            println!("{}", pool_path(&args[1], &args[2], &args[3]));
            ExitCode::SUCCESS
        }
        cmd => {
            let conf = match load(&conf_path) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("reprepro: {e}");
                    return ExitCode::from(1);
                }
            };
            match cmd {
                "show" => {
                    if json {
                        let comps: Vec<String> = conf
                            .components
                            .iter()
                            .map(|c| format!("\"{}\"", json_esc(c)))
                            .collect();
                        let arches: Vec<String> = conf
                            .architectures
                            .iter()
                            .map(|a| format!("\"{}\"", json_esc(a)))
                            .collect();
                        println!(
                            "{{\"codename\":\"{}\",\"suite\":\"{}\",\"components\":[{}],\"architectures\":[{}],\"dry_run\":{dry_run}}}",
                            json_esc(&conf.codename),
                            json_esc(&conf.suite),
                            comps.join(","),
                            arches.join(",")
                        );
                    } else {
                        println!("Codename: {}", conf.codename);
                        println!("Suite: {}", conf.suite);
                        println!("Components: {}", conf.components.join(" "));
                        println!("Architectures: {}", conf.architectures.join(" "));
                        println!("Origin: {}", conf.origin);
                        println!("Label: {}", conf.label);
                        println!("SignWith: {}", conf.sign_with.join(" "));
                        println!("Pdiffs: {}", conf.pdiffs);
                        println!("Updates: {}", conf.updates.join(" "));
                        println!("Pulls: {}", conf.pulls.join(" "));
                        println!("Update stanzas: {}", conf.update_stanzas.len());
                        println!("Pull stanzas: {}", conf.pull_stanzas.len());
                    }
                    ExitCode::SUCCESS
                }
                "indices" => {
                    let paths = index_paths(&conf);
                    if json {
                        let items: Vec<String> = paths
                            .iter()
                            .map(|p| format!("\"{}\"", json_esc(p)))
                            .collect();
                        println!("{{\"indices\":[{}]}}", items.join(","));
                    } else {
                        for p in paths {
                            println!("{p}");
                        }
                    }
                    ExitCode::SUCCESS
                }
                "release" => {
                    print!("{}", render_release_header(&conf));
                    ExitCode::SUCCESS
                }
                other => {
                    eprintln!("reprepro: unknown command {other:?}");
                    eprint!("{USAGE}");
                    ExitCode::from(2)
                }
            }
        }
    }
}
