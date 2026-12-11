//! Snapshot directory trees with content-defined chunking, and explain where
//! the disk space went between two snapshots.
//!
//! The pieces, in the order data flows through them:
//!
//! * [`cdc`] cuts file contents into chunks with FastCDC;
//! * [`scan`] walks a tree, chunks every file and hashes every chunk;
//! * [`snapshot`] stores what a scan saw in a compact, checksummed file;
//! * [`diff`] classes every byte of two snapshots as new, copied, kept or freed
//!   and rolls that up the directory tree;
//! * [`report`] and [`svg`] turn a diff into text and a chart.
//!
//! Content-defined chunking is what lets a diff recognise content that moved
//! or shifted inside a file:
//!
//! ```
//! use std::collections::HashSet;
//! use whither::cdc::{Chunker, Params};
//!
//! let chunker = Chunker::new(Params::with_avg(4096)?)?;
//! let mut x = 1u32;
//! let original: Vec<u8> = (0..200_000).map(|_| { x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345); (x >> 16) as u8 }).collect();
//! let edited = [b"one new line at the top\n", &original[..]].concat();
//!
//! let before: HashSet<&[u8]> = chunker.chunks(&original).collect();
//! let reused: usize = chunker.chunks(&edited).filter(|c| before.contains(c)).map(|c| c.len()).sum();
//! assert!(reused > 190_000);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

pub mod cdc;
pub mod diff;
pub mod report;
pub mod scan;
pub mod snapshot;
pub mod svg;
