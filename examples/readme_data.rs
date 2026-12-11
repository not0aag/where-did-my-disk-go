//! Writes the numbers behind the README's pictures as CSV files.
//!
//! ```text
//! cargo run --release --example readme_data -- OLD_DIR NEW_DIR FILE OUT_DIR
//! ```
//!
//! For the README, OLD_DIR and NEW_DIR are the Go 1.24.7 and 1.25.1 toolchains and FILE is
//! `bin/go` from Go 1.25.1. It writes:
//!
//! - `sizes.csv`: the whole-tree totals of the diff at four chunk sizes, and how big the old
//!   tree's snapshot is at each;
//! - `dirs.csv`: the flow of every path down to depth 4 at the default chunk size;
//! - `chunks.csv`: where the first 4 MiB of FILE is cut, by fixed blocks and by FastCDC, before
//!   and after inserting one byte 1 MiB in, and whether each piece of the edited file is in the
//!   original.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::Path;

use whither::cdc::{Chunker, Params};
use whither::diff::diff;
use whither::scan::{Options, scan};
use whither::snapshot::display_path;

type Fallible<T> = Result<T, Box<dyn std::error::Error>>;

const WINDOW: usize = 4 << 20;
const EDIT_AT: usize = 1 << 20;

fn main() -> Fallible<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [old, new, file, out] = args.as_slice() else {
        return Err("usage: readme_data OLD_DIR NEW_DIR FILE OUT_DIR".into());
    };
    let out = Path::new(out);
    std::fs::create_dir_all(out)?;

    let mut sizes = String::from("avg,new,copied,kept,freed,moved_out,kept_before,snapshot_bytes\n");
    let mut dirs = String::from("path,depth,is_dir,new,copied,kept,freed,moved_out,kept_before\n");
    for avg in [4 << 10, 16 << 10, 64 << 10, 1 << 20] {
        let options = Options {
            params: Params::with_avg(avg)?,
            one_file_system: false,
        };
        let a = scan(Path::new(old), options)?.snapshot;
        let b = scan(Path::new(new), options)?.snapshot;
        let d = diff(&a, &b).map_err(|e| e.to_string())?;
        let f = d.nodes[0].flow;
        writeln!(
            sizes,
            "{avg},{},{},{},{},{},{},{}",
            f.new,
            f.copied,
            f.kept,
            f.freed,
            f.left,
            f.kept_before,
            a.encode().len()
        )?;
        if avg == 64 << 10 {
            for n in &d.nodes {
                let depth = if n.path.is_empty() {
                    0
                } else {
                    n.path.iter().filter(|&&b| b == b'/').count() + 1
                };
                if depth > 4 {
                    continue;
                }
                let f = n.flow;
                let path = display_path(&n.path).replace(',', "_");
                writeln!(
                    dirs,
                    "{path},{depth},{},{},{},{},{},{},{}",
                    n.is_dir, f.new, f.copied, f.kept, f.freed, f.left, f.kept_before
                )?;
            }
        }
    }
    std::fs::write(out.join("sizes.csv"), sizes)?;
    std::fs::write(out.join("dirs.csv"), dirs)?;

    let original = std::fs::read(file)?;
    let edited = [&original[..EDIT_AT], b"!", &original[EDIT_AT..]].concat();
    let chunker = Chunker::new(Params::with_avg(64 << 10)?)?;
    let mut chunks = String::from("method,version,start,len,in_original\n");
    for method in ["fixed", "fastcdc"] {
        let cut = |data: &[u8]| -> Vec<(usize, usize)> {
            let mut pieces = Vec::new();
            let mut start = 0;
            while start < data.len() {
                let len = if method == "fixed" {
                    (64 << 10).min(data.len() - start)
                } else {
                    chunker.cut(&data[start..])
                };
                pieces.push((start, len));
                start += len;
            }
            pieces
        };
        let before = cut(&original);
        let known: HashSet<[u8; 32]> = before
            .iter()
            .map(|&(s, l)| *blake3::hash(&original[s..s + l]).as_bytes())
            .collect();
        for (version, data, pieces) in [("original", &original, &before), ("edited", &edited, &cut(&edited))] {
            for &(s, l) in pieces.iter().filter(|p| p.0 < WINDOW) {
                let found = known.contains(blake3::hash(&data[s..s + l]).as_bytes());
                writeln!(chunks, "{method},{version},{s},{l},{found}")?;
            }
        }
    }
    std::fs::write(out.join("chunks.csv"), chunks)?;
    Ok(())
}
