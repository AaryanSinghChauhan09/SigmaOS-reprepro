// SPDX-License-Identifier: GPL-3.0-or-later
#![forbid(unsafe_code)]
//! reprepro — repository configuration and layout inspection.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use sigmaos_reprepro::{index_paths, parse_conf, pool_path, render_release_header};

const USAGE: &str = "usage: reprepro [options] <command> [args]\n\
\x20  show [FILE]           parse reprepro.conf and print a summary\n\
\x20  indices [FILE]        list every index path the repo should contain\n\
\x20  release [FILE]        render the Release header fields\n\
\x20  pool COMPONENT NAME FILE   print the pool/ path for a package file\n\
\x20options:\n\
\x20      --conf=FILE       reprepro.conf path (default reprepro.conf)\n\
\x20  -h, --help            this help\n";

fn load(path: &PathBuf) -> Result<sigmaos_reprepro::Conf, String> {
    let text =
        fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    parse_conf(&text).map_err(|e| format!("{}: {e}", path.display()))
}

fn main() -> ExitCode {
    let mut conf_path = PathBuf::from("reprepro.conf");
    let mut args: Vec<String> = Vec::new();
    for a in env::args().skip(1) {
        if let Some(v) = a.strip_prefix("--conf=") {
            conf_path = PathBuf::from(v);
        } else {
            args.push(a);
        }
    }
    if args.iter().any(|a| a == "-h" || a == "--help") || args.is_empty() {
        eprint!("{USAGE}");
        return ExitCode::from(if args.is_empty() { 2 } else { 0 });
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
                    ExitCode::SUCCESS
                }
                "indices" => {
                    for p in index_paths(&conf) {
                        println!("{p}");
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
