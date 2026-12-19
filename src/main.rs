// SPDX-License-Identifier: GPL-3.0-or-later
#![forbid(unsafe_code)]
//! SigmaOS-udev-rules — CLI over udev/sysctl-style rule files.
//!
//! Commands:
//!   check <file>    Parse and validate a rule file
//!   render <file>   Parse and print canonical rule text
//!   count <file>    Print the number of rules
//!
//! Use `-` as <file> to read from stdin.

use std::io::Read;
use std::path::Path;
use std::process::ExitCode;

use sigmaos_udev_rules::RuleFile;

fn fail(msg: impl std::fmt::Display) -> ExitCode {
    eprintln!("udev-rules: {msg}");
    ExitCode::FAILURE
}

fn usage() -> ! {
    eprintln!(
        "usage: udev-rules <command> <file>\n\
         \n\
         commands:\n\
         \x20 check <file>\n\
         \x20 render <file>\n\
         \x20 count <file>\n\
         \n\
         <file> may be `-` for stdin"
    );
    std::process::exit(2);
}

fn load(path: &str) -> Result<RuleFile, String> {
    let text = if path == "-" {
        let mut buf = String::new();
        std::io::stdin()
            .read_to_string(&mut buf)
            .map_err(|e| format!("cannot read stdin: {e}"))?;
        buf
    } else {
        std::fs::read_to_string(Path::new(path)).map_err(|e| format!("cannot read {path}: {e}"))?
    };
    RuleFile::parse(&text).map_err(|e| e.to_string())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 2 {
        usage();
    }
    let file = match load(&args[1]) {
        Ok(f) => f,
        Err(e) => return fail(e),
    };
    match args[0].as_str() {
        "check" => {
            println!("ok: {} rule(s) in {}", file.len(), args[1]);
            ExitCode::SUCCESS
        }
        "render" => {
            print!("{}", file.render());
            ExitCode::SUCCESS
        }
        "count" => {
            println!("{}", file.len());
            ExitCode::SUCCESS
        }
        _ => usage(),
    }
}
