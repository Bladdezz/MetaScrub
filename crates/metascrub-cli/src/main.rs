use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use metascrub_core::{expand_paths, inspect, scrub, OutputMode, ScrubOptions};
use serde::Serialize;

/// Inspect and remove metadata (EXIF, GPS, XMP, document properties, audio
/// tags) from images, PDFs, office documents and audio files.
#[derive(Parser)]
#[command(name = "metascrub", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// List the metadata in files (directories are searched recursively).
    Inspect {
        #[arg(required = true)]
        paths: Vec<PathBuf>,
        /// Print JSON instead of text.
        #[arg(long)]
        json: bool,
    },
    /// Remove metadata. By default a cleaned copy is written next to each file.
    Scrub {
        #[arg(required = true)]
        paths: Vec<PathBuf>,
        #[command(flatten)]
        output: OutputArgs,
        /// Print JSON instead of text.
        #[arg(long)]
        json: bool,
    },
}

#[derive(Args)]
#[group(multiple = false)]
struct OutputArgs {
    /// Replace the original files.
    #[arg(long)]
    in_place: bool,
    /// Write cleaned files into this directory instead.
    #[arg(long, value_name = "DIR")]
    out_dir: Option<PathBuf>,
    /// Suffix for cleaned copies (default ".clean": photo.jpg -> photo.clean.jpg).
    #[arg(long, value_name = "SUFFIX")]
    suffix: Option<String>,
}

impl OutputArgs {
    fn mode(self) -> OutputMode {
        if self.in_place {
            OutputMode::InPlace
        } else if let Some(path) = self.out_dir {
            OutputMode::Directory { path }
        } else if let Some(suffix) = self.suffix {
            OutputMode::Copy { suffix }
        } else {
            OutputMode::default()
        }
    }
}

#[derive(Serialize)]
#[serde(untagged)]
enum JsonResult<T> {
    Ok(T),
    Err { path: PathBuf, error: String },
}

fn main() -> ExitCode {
    match Cli::parse().command {
        Command::Inspect { paths, json } => run_inspect(paths, json),
        Command::Scrub { paths, output, json } => run_scrub(paths, output.mode(), json),
    }
}

fn run_inspect(paths: Vec<PathBuf>, json: bool) -> ExitCode {
    let mut failed = false;
    let mut results = Vec::new();
    for path in expand_paths(&paths) {
        match inspect(&path) {
            Ok(report) if json => results.push(JsonResult::Ok(report)),
            Ok(report) => {
                println!("{} ({})", path.display(), report.kind.label());
                if report.entries.is_empty() {
                    println!("  no metadata found");
                }
                for e in &report.entries {
                    let flag = if e.sensitive { "!" } else { " " };
                    println!(" {flag} [{}] {}: {}", e.group, e.key, e.value);
                }
                println!();
            }
            Err(e) => {
                failed = true;
                if json {
                    results.push(JsonResult::Err { path, error: e.to_string() });
                } else {
                    eprintln!("{}: {e}", path.display());
                }
            }
        }
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&results).expect("serializable"));
    }
    exit(failed)
}

fn run_scrub(paths: Vec<PathBuf>, output: OutputMode, json: bool) -> ExitCode {
    let options = ScrubOptions { output };
    let mut failed = false;
    let mut results = Vec::new();
    for path in expand_paths(&paths) {
        match scrub(&path, &options) {
            Ok(outcome) if json => results.push(JsonResult::Ok(outcome)),
            Ok(outcome) => {
                let kept = if outcome.remaining.is_empty() {
                    String::new()
                } else {
                    let keys: Vec<_> = outcome.remaining.iter().map(|e| e.key.as_str()).collect();
                    format!(" (kept: {})", keys.join(", "))
                };
                println!(
                    "{} -> {}: removed {} entries{kept}",
                    path.display(),
                    outcome.output.display(),
                    outcome.removed
                );
            }
            Err(e) => {
                failed = true;
                if json {
                    results.push(JsonResult::Err { path, error: e.to_string() });
                } else {
                    eprintln!("{}: {e}", path.display());
                }
            }
        }
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&results).expect("serializable"));
    }
    exit(failed)
}

fn exit(failed: bool) -> ExitCode {
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
