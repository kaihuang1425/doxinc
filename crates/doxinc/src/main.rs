//! `doxinc Doxyfile`: Doxygen-compatible XML for C headers, rebuilt incrementally.

mod cache;
mod comment;
mod config;
mod discover;
mod doc;
mod emit;
mod extract;
mod fp;
mod md5;
mod model;
mod preproc;
mod run;
mod world;

use run::{Failure, Options, Report};
use std::path::PathBuf;
use std::process::ExitCode;

const HELP: &str = "\
Usage: doxinc [OPTIONS] [Doxyfile]

Writes Doxygen-compatible XML for C headers and reuses earlier work.
The Doxyfile defaults to `Doxyfile` in the current directory.

Options:
  --explain        Say why each file was parsed, written or skipped
  --clean          Ignore the cache and remove retired files
  --report FILE    Also write the JSON report to FILE
                   (always written to <OUTPUT_DIRECTORY>/.doxinc/last-run.json)
  --threads N      Worker threads (default: NUM_PROC_THREADS if above 1, else all)
  --version        Print the version and the parser it was built with
  --help           Print this help

Exit codes: 0 done, 1 Doxyfile refused, 2 input refused, 3 file system error.
Nothing is published when the exit code is not 0.";

fn main() -> ExitCode {
    let mut explain = false;
    let mut report_to: Option<PathBuf> = None;
    let mut opt = Options {
        clean: false,
        threads: None,
    };
    let mut doxyfile: Option<PathBuf> = None;
    let mut args = std::env::args_os().skip(1);
    while let Some(a) = args.next() {
        match a.to_str() {
            Some("--explain") => explain = true,
            Some("--clean") => opt.clean = true,
            Some("--report") => match args.next() {
                Some(p) => report_to = Some(p.into()),
                None => return usage("--report needs a file name"),
            },
            Some("--threads") => {
                let n = args.next().and_then(|n| n.to_str()?.parse().ok());
                match n {
                    Some(n) if n > 0 => opt.threads = Some(n),
                    _ => return usage("--threads needs a positive number"),
                }
            }
            Some("--version" | "-v") => {
                println!("doxinc {} ({})", env!("CARGO_PKG_VERSION"), run::BUILD);
                println!("output format: Doxygen {} XML", emit::DOXYGEN_VERSION);
                return ExitCode::SUCCESS;
            }
            Some("--help" | "-h") => {
                println!("{HELP}");
                return ExitCode::SUCCESS;
            }
            Some(s) if s.starts_with('-') => return usage(&format!("unknown option `{s}`")),
            _ if doxyfile.is_some() => return usage("only one Doxyfile can be given"),
            _ => doxyfile = Some(a.into()),
        }
    }
    let doxyfile = doxyfile.unwrap_or_else(|| "Doxyfile".into());
    let base = match std::env::current_dir() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("error: current directory: {e}");
            return ExitCode::from(3);
        }
    };
    match run::run(&doxyfile, &base, &opt) {
        Ok(r) => {
            for w in &r.warnings {
                eprintln!("warning: {w}");
            }
            if explain {
                print_explanation(&r);
            } else {
                println!("{}", summary(&r));
            }
            if let Some(to) = report_to
                && let Err(e) = serde_json::to_string_pretty(&r)
                    .map_err(std::io::Error::other)
                    .and_then(|j| std::fs::write(&to, j))
            {
                eprintln!("error: {}: {e}", to.display());
                return ExitCode::from(3);
            }
            ExitCode::SUCCESS
        }
        Err(Failure::Config(d)) => {
            d.iter().for_each(|d| eprintln!("{d}"));
            eprintln!(
                "doxinc: {} setting(s) refused; nothing was written",
                d.len()
            );
            ExitCode::from(1)
        }
        Err(Failure::Input(d)) => {
            d.iter().for_each(|d| eprintln!("{d}"));
            eprintln!("doxinc: {} input problem(s); nothing was written", d.len());
            ExitCode::from(2)
        }
        Err(Failure::Io(e)) => {
            eprintln!("error: {e}");
            ExitCode::from(3)
        }
    }
}

fn usage(msg: &str) -> ExitCode {
    eprintln!("error: {msg}\n\n{HELP}");
    ExitCode::from(1)
}

fn summary(r: &Report) -> String {
    format!(
        "{}: parsed {} of {} inputs, wrote {} of {} XML files, retired {}, in {:.0} ms",
        r.result,
        r.parsed.len(),
        r.inputs,
        r.written.len(),
        r.outputs,
        r.retired.len(),
        r.milliseconds["total"]
    )
}

fn print_explanation(r: &Report) {
    if let Some(why) = &r.full_rebuild {
        println!("full rebuild: {why}");
    } else {
        for p in &r.parsed {
            println!("parsed {}: {}", p.file, p.reasons.join("; "));
        }
        let reused = r.inputs - r.parsed.len();
        println!(
            "skipped parsing {reused} input(s): same content hash, same directives in every included file, same configuration and tool versions"
        );
        for o in &r.rendered {
            let state = if r.written.contains(&o.file) {
                "wrote"
            } else {
                "checked"
            };
            let note = if state == "checked" {
                " (text is identical, timestamp kept)"
            } else {
                ""
            };
            println!("{state} {}: {}{note}", o.file, o.reasons.join("; "));
        }
        println!(
            "skipped rendering {} XML file(s): same symbols, and every name they refer to still resolves the same way",
            r.outputs - r.rendered.len()
        );
        for o in &r.retired {
            println!("retired {o}: its symbols no longer exist");
        }
    }
    println!("{}", summary(r));
}
