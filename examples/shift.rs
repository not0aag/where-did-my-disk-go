//! How much of an edited file can be found in the original, with fixed-size
//! blocks and with FastCDC chunks of the same average size.
//!
//! ```text
//! cargo run --release --example shift -- path/to/some/large/file
//! ```

use std::collections::HashSet;

use whither::cdc::{Chunker, Params};

const BLOCK: usize = 64 * 1024;

/// Fixed-size blocks when `cdc` is `None`, content-defined chunks otherwise.
fn pieces<'a>(data: &'a [u8], cdc: Option<&Chunker>) -> Vec<&'a [u8]> {
    match cdc {
        Some(chunker) => chunker.chunks(data).collect(),
        None => data.chunks(BLOCK).collect(),
    }
}

/// Percentage of `edited` that is in pieces `original` also has.
fn reused(original: &[u8], edited: &[u8], cdc: Option<&Chunker>) -> f64 {
    let known: HashSet<[u8; 32]> = pieces(original, cdc)
        .iter()
        .map(|c| *blake3::hash(c).as_bytes())
        .collect();
    let found: usize = pieces(edited, cdc)
        .iter()
        .filter(|c| known.contains(blake3::hash(c).as_bytes()))
        .map(|c| c.len())
        .sum();
    found as f64 * 100.0 / edited.len() as f64
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).ok_or("usage: shift FILE")?;
    let original = std::fs::read(&path)?;
    let chunker = Chunker::new(Params::with_avg(BLOCK as u32)?)?;

    let mid = original.len() / 2;
    let edits: Vec<(&str, Vec<u8>)> = vec![
        ("insert 1 byte at the start", [&b"!"[..], &original].concat()),
        (
            "insert 1 byte in the middle",
            [&original[..mid], b"!", &original[mid..]].concat(),
        ),
        (
            "delete 100 bytes in the middle",
            [&original[..mid], &original[mid + 100..]].concat(),
        ),
        ("overwrite 1 byte in the middle", {
            let mut v = original.clone();
            v[mid] ^= 0xff;
            v
        }),
    ];
    println!(
        "{path}: {} bytes, 64 KiB blocks vs FastCDC with a 64 KiB average\n",
        original.len()
    );
    println!("{:<32} {:>14} {:>14}", "edit", "fixed blocks", "FastCDC");
    for (name, edited) in &edits {
        println!(
            "{name:<32} {:>13.2}% {:>13.2}%",
            reused(&original, edited, None),
            reused(&original, edited, Some(&chunker))
        );
    }
    Ok(())
}
