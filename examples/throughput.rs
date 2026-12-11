//! Single-core throughput of cut-point search, of BLAKE3, and of both, on
//! data held in memory.
//!
//! ```text
//! cargo run --release --example throughput -- [FILE]
//! ```
//! Without a file it uses 256 MiB of pseudo-random bytes.

use std::time::Instant;

use whither::cdc::{Chunker, Params};

fn best_of<T>(runs: usize, mut f: impl FnMut() -> T) -> (f64, T) {
    let mut best = f64::INFINITY;
    let mut out = None;
    for _ in 0..runs {
        let t = Instant::now();
        let v = f();
        best = best.min(t.elapsed().as_secs_f64());
        out = Some(v);
    }
    (best, out.unwrap_or_else(|| unreachable!()))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let data = match std::env::args().nth(1) {
        Some(path) => std::fs::read(path)?,
        None => {
            let mut x = 0x2545_f491_4f6c_dd1du64;
            (0..256 << 20)
                .map(|_| {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    (x >> 32) as u8
                })
                .collect()
        }
    };
    let mib = data.len() as f64 / (1 << 20) as f64;
    for avg in [8 * 1024, 64 * 1024, 1024 * 1024] {
        let chunker = Chunker::new(Params::with_avg(avg)?)?;
        let (cut, n) = best_of(5, || chunker.chunks(&data).count());
        let (both, _) = best_of(5, || {
            chunker
                .chunks(&data)
                .map(|c| blake3::hash(c).as_bytes()[0])
                .fold(0u8, |a, b| a ^ b)
        });
        println!(
            "avg {:>7}: {n:>6} chunks, mean {:>7.0} B, cut points {:>6.0} MiB/s, cut + BLAKE3 {:>6.0} MiB/s",
            avg,
            data.len() as f64 / n as f64,
            mib / cut,
            mib / both
        );
    }
    let (hash, _) = best_of(5, || blake3::hash(&data));
    println!("BLAKE3 over the whole buffer, one call: {:.0} MiB/s", mib / hash);
    Ok(())
}
