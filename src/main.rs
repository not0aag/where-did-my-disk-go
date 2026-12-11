//! The `whither` command.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use clap::{Parser, Subcommand};
use whither::cdc::Params;
use whither::report::{self, TreeOptions};
use whither::scan::{self, Options};
use whither::snapshot::Snapshot;

/// Snapshot directory trees and explain where the disk space went.
#[derive(Parser)]
#[command(version, about, long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(clap::Args, Clone, Copy)]
struct ScanArgs {
    /// Target average chunk size, such as 64K or 1M. A power of two from 256
    /// to 4M. Only snapshots taken with the same size can be compared.
    #[arg(long, value_name = "SIZE", value_parser = parse_size, default_value = "64K")]
    avg: u32,
    /// Stay on the filesystem of the directory being scanned, like `du -x`.
    #[arg(short = 'x', long)]
    one_file_system: bool,
}

#[derive(Subcommand)]
enum Command {
    /// Scan a directory and save a snapshot of it.
    Snap {
        /// The directory to scan.
        dir: PathBuf,
        /// Where to write the snapshot.
        #[arg(short, long)]
        output: PathBuf,
        #[command(flatten)]
        scan: ScanArgs,
    },
    /// Explain what changed between two snapshots. Either may be a directory,
    /// which is scanned on the spot.
    Diff {
        /// The older snapshot or directory.
        old: PathBuf,
        /// The newer snapshot or directory.
        new: PathBuf,
        /// Also draw the change as an SVG chart.
        #[arg(long, value_name = "FILE")]
        svg: Option<PathBuf>,
        /// Levels of the change tree to print.
        #[arg(long, default_value_t = 6)]
        depth: usize,
        /// Hide paths that account for less than this percentage of the change.
        #[arg(long, value_name = "PERCENT", default_value_t = 2.0)]
        min_share: f64,
        #[command(flatten)]
        scan: ScanArgs,
    },
    /// Find repeated content in a snapshot or directory.
    Dupes {
        /// A snapshot or a directory.
        target: PathBuf,
        /// How many groups of identical files to list.
        #[arg(long, default_value_t = 10)]
        top: usize,
        #[command(flatten)]
        scan: ScanArgs,
    },
    /// Summarize a snapshot.
    Show {
        /// The snapshot.
        snapshot: PathBuf,
    },
}

fn parse_size(s: &str) -> Result<u32, String> {
    let (digits, mult) = match s.as_bytes().last() {
        Some(b'K' | b'k') => (&s[..s.len() - 1], 1 << 10),
        Some(b'M' | b'm') => (&s[..s.len() - 1], 1 << 20),
        _ => (s, 1),
    };
    let n: u32 = digits
        .parse()
        .map_err(|_| format!("`{s}` is not a size like 64K or 1M"))?;
    let n = n.checked_mul(mult).ok_or_else(|| format!("`{s}` is too large"))?;
    Params::with_avg(n).map(|p| p.avg).map_err(|e| e.to_string())
}

type Fallible<T> = Result<T, Box<dyn std::error::Error>>;

fn take(dir: &Path, params: Params, one_file_system: bool) -> Fallible<Snapshot> {
    let start = Instant::now();
    let scan = scan::scan(
        dir,
        Options {
            params,
            one_file_system,
        },
    )?;
    let secs = start.elapsed().as_secs_f64();
    let t = scan.snapshot.totals();
    eprintln!(
        "scanned {}: {} files, {} in {secs:.2} s ({}/s)",
        dir.display(),
        t.files,
        report::bytes(t.size),
        report::bytes((t.size as f64 / secs.max(1e-9)) as u64),
    );
    for w in scan.warnings.iter().take(5) {
        eprintln!("warning: {w}");
    }
    if scan.warnings.len() > 5 {
        eprintln!("warning: {} more paths could not be read", scan.warnings.len() - 5);
    }
    Ok(scan.snapshot)
}

/// A directory is scanned with `params`; anything else is read as a snapshot.
fn open(path: &Path, params: Params, one_fs: bool) -> Fallible<Snapshot> {
    if path.is_dir() {
        take(path, params, one_fs)
    } else {
        Snapshot::load(path).map_err(|e| format!("{}: {e}", path.display()).into())
    }
}

fn print(text: &str) -> Fallible<()> {
    match io::stdout().lock().write_all(text.as_bytes()) {
        // `whither diff a b | head` closes the pipe early; that is not an error.
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        other => Ok(other?),
    }
}

fn run(cli: Cli) -> Fallible<()> {
    match cli.command {
        Command::Snap { dir, output, scan } => {
            let snap = take(&dir, Params::with_avg(scan.avg)?, scan.one_file_system)?;
            let bytes = snap.encode();
            std::fs::write(&output, &bytes).map_err(|e| format!("{}: {e}", output.display()))?;
            eprintln!("wrote {} ({})", output.display(), report::bytes(bytes.len() as u64));
        }
        Command::Diff {
            old,
            new,
            svg,
            depth,
            min_share,
            scan,
        } => {
            let mut params = Params::with_avg(scan.avg)?;
            // A directory compared with a snapshot is scanned the way the
            // snapshot was taken.
            for p in [&old, &new] {
                if !p.is_dir() {
                    params = Snapshot::load(p).map_err(|e| format!("{}: {e}", p.display()))?.params;
                    break;
                }
            }
            let a = open(&old, params, scan.one_file_system)?;
            let b = open(&new, params, scan.one_file_system)?;
            let d = whither::diff::diff(&a, &b)?;
            let opt = TreeOptions {
                depth,
                min_share: min_share / 100.0,
                ..TreeOptions::default()
            };
            print(&report::diff_report(
                &d,
                &old.display().to_string(),
                &new.display().to_string(),
                &opt,
            ))?;
            if let Some(path) = svg {
                let title = format!("{} -> {}", old.display(), new.display());
                std::fs::write(&path, whither::svg::icicle(&d, &title, depth.min(8)))
                    .map_err(|e| format!("{}: {e}", path.display()))?;
            }
        }
        Command::Dupes { target, top, scan } => {
            let s = open(&target, Params::with_avg(scan.avg)?, scan.one_file_system)?;
            print(&report::dupes_report(&s, top))?;
        }
        Command::Show { snapshot } => {
            let s = Snapshot::load(&snapshot).map_err(|e| format!("{}: {e}", snapshot.display()))?;
            print(&report::show_report(&s))?;
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("whither: {e}");
            ExitCode::from(2)
        }
    }
}
