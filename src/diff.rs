//! Comparing two snapshots and saying where the bytes went.
//!
//! Every byte of every file in the newer snapshot (B) is put in one of three
//! classes by asking where its chunk was in the older one (A):
//!
//! * **kept**: the file at the same path in A had this chunk;
//! * **copied**: some other file in A had it (a move, a copy, a rename, or a
//!   file assembled from pieces of others);
//! * **new**: no file in A had it.
//!
//! The bytes of A are classed the same way against B, as kept, **left** (the
//! content is still in B, at another path) and **freed** (gone). A path's
//! growth is then `(new + copied + kept) - (freed + left + kept_before)`, and
//! the classes say what kind of growth it was. The sums are rolled up the
//! directory tree.
//!
//! Byte counts are apparent sizes: what the files contain. Allocated sizes
//! are carried alongside, because sparse files and filesystem overhead make
//! the two differ, and a disk fills up in allocated bytes.

use std::collections::{HashMap, HashSet};
use std::fmt;

use crate::snapshot::{ChunkId, Entry, Kind, Snapshot, Totals};

/// Where the bytes under one path came from and went to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flow {
    /// In B, in chunks no file in A had.
    pub new: u64,
    /// In B, in chunks that A had at another path.
    pub copied: u64,
    /// In B, in chunks the same path had in A.
    pub kept: u64,
    /// In A, in chunks no file in B has.
    pub freed: u64,
    /// In A, in chunks B has at another path.
    pub left: u64,
    /// In A, in chunks the same path still has in B.
    pub kept_before: u64,
    /// Allocated bytes in A.
    pub alloc_before: u64,
    /// Allocated bytes in B.
    pub alloc_after: u64,
}

impl Flow {
    /// Apparent bytes in A.
    pub fn before(&self) -> u64 {
        self.freed + self.left + self.kept_before
    }

    /// Apparent bytes in B.
    pub fn after(&self) -> u64 {
        self.new + self.copied + self.kept
    }

    /// Change in apparent bytes.
    pub fn growth(&self) -> i128 {
        i128::from(self.after()) - i128::from(self.before())
    }

    /// Change in allocated bytes.
    pub fn alloc_growth(&self) -> i128 {
        i128::from(self.alloc_after) - i128::from(self.alloc_before)
    }

    /// Bytes that changed at all, in either direction. Ranks paths where a
    /// lot happened even when the sizes cancel out.
    pub fn churn(&self) -> u64 {
        self.new + self.copied + self.freed + self.left
    }

    fn add(&mut self, o: &Flow) {
        self.new += o.new;
        self.copied += o.copied;
        self.kept += o.kept;
        self.freed += o.freed;
        self.left += o.left;
        self.kept_before += o.kept_before;
        self.alloc_before += o.alloc_before;
        self.alloc_after += o.alloc_after;
    }
}

/// A path in either snapshot, with its rolled-up flow.
#[derive(Clone, Debug)]
pub struct Node {
    /// Full path relative to the root; empty for the root.
    pub path: Vec<u8>,
    /// Whether this path is a directory in whichever snapshot has it (in B
    /// if both do).
    pub is_dir: bool,
    /// Whether the path exists in A and in B.
    pub in_before: bool,
    /// Whether the path exists in B.
    pub in_after: bool,
    /// Bytes under this path.
    pub flow: Flow,
    /// Indices of child nodes, sorted by path.
    pub children: Vec<usize>,
}

impl Node {
    /// The last component of the path, for printing.
    pub fn name(&self) -> String {
        let name = self.path.rsplit(|&b| b == b'/').next().unwrap_or_default();
        crate::snapshot::display_path(name)
    }
}

/// A file whose content is unchanged but whose path is new.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rename {
    /// Its path in A.
    pub from: Vec<u8>,
    /// Its path in B.
    pub to: Vec<u8>,
    /// Its size.
    pub size: u64,
}

/// The comparison of two snapshots.
#[derive(Clone, Debug)]
pub struct Diff {
    /// Every path in either snapshot. Index 0 is the root.
    pub nodes: Vec<Node>,
    /// Files that moved without changing, largest first.
    pub renames: Vec<Rename>,
    /// Totals for A.
    pub before: Totals,
    /// Totals for B.
    pub after: Totals,
}

/// The two snapshots were chunked with different parameters, so their chunk
/// ids say nothing about each other.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParamsDiffer;

impl fmt::Display for ParamsDiffer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the snapshots were taken with different chunking parameters and cannot be compared")
    }
}

impl std::error::Error for ParamsDiffer {}

/// The chunk list of the file an entry names, following a hard link to its
/// target. `None` for anything that is not a readable file.
fn contents<'a>(s: &'a Snapshot, e: &'a Entry) -> Option<&'a [u32]> {
    match &e.kind {
        Kind::File { chunks } => Some(chunks),
        Kind::HardLink { target } => match &s.entries[*target as usize].kind {
            Kind::File { chunks } => Some(chunks),
            _ => None,
        },
        _ => None,
    }
}

struct Side<'a> {
    snap: &'a Snapshot,
    by_path: HashMap<&'a [u8], &'a Entry>,
    all: HashSet<ChunkId>,
}

impl<'a> Side<'a> {
    fn new(snap: &'a Snapshot) -> Side<'a> {
        let by_path = snap.entries.iter().map(|e| (&e.path[..], e)).collect();
        let all = snap
            .entries
            .iter()
            .filter_map(|e| match &e.kind {
                Kind::File { chunks } => Some(chunks),
                _ => None,
            })
            .flatten()
            .map(|&c| snap.chunks[c as usize].id)
            .collect();
        Side { snap, by_path, all }
    }

    fn ids_at(&self, path: &[u8]) -> HashSet<ChunkId> {
        self.by_path
            .get(path)
            .and_then(|e| contents(self.snap, e))
            .map(|list| list.iter().map(|&c| self.snap.chunks[c as usize].id).collect())
            .unwrap_or_default()
    }
}

/// Classify each byte of a file against the other snapshot. Returns
/// (bytes in chunks the same path has there, at another path, nowhere).
fn classify(own: &Snapshot, chunks: &[u32], same_path: &HashSet<ChunkId>, other: &Side<'_>) -> (u64, u64, u64) {
    let (mut same, mut elsewhere, mut nowhere) = (0, 0, 0);
    for &c in chunks {
        let chunk = own.chunks[c as usize];
        let len = u64::from(chunk.len);
        if same_path.contains(&chunk.id) {
            same += len;
        } else if other.all.contains(&chunk.id) {
            elsewhere += len;
        } else {
            nowhere += len;
        }
    }
    (same, elsewhere, nowhere)
}

fn file_digest(s: &Snapshot, chunks: &[u32]) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    for &c in chunks {
        h.update(&s.chunks[c as usize].id);
    }
    *h.finalize().as_bytes()
}

struct Tree {
    nodes: Vec<Node>,
    index: HashMap<Vec<u8>, usize>,
}

impl Tree {
    fn node(&mut self, path: &[u8], is_dir: bool) -> usize {
        if let Some(&i) = self.index.get(path) {
            if is_dir {
                self.nodes[i].is_dir = true;
            }
            return i;
        }
        let parent = match path.iter().rposition(|&b| b == b'/') {
            Some(cut) => Some(self.node(&path[..cut], true)),
            None if path.is_empty() => None,
            None => Some(self.node(&[], true)),
        };
        let i = self.nodes.len();
        self.nodes.push(Node {
            path: path.to_vec(),
            is_dir,
            in_before: false,
            in_after: false,
            flow: Flow::default(),
            children: Vec::new(),
        });
        self.index.insert(path.to_vec(), i);
        if let Some(p) = parent {
            self.nodes[p].children.push(i);
        }
        i
    }
}

/// Compare snapshot `a` (before) with `b` (after).
pub fn diff(a: &Snapshot, b: &Snapshot) -> Result<Diff, ParamsDiffer> {
    if a.params != b.params {
        return Err(ParamsDiffer);
    }
    let side_a = Side::new(a);
    let side_b = Side::new(b);
    let mut tree = Tree {
        nodes: Vec::new(),
        index: HashMap::new(),
    };
    tree.node(&[], true);
    // Each path's own bytes, before rolling up.
    let mut own: Vec<Flow> = Vec::new();

    for e in &a.entries {
        let i = tree.node(&e.path, matches!(e.kind, Kind::Dir));
        tree.nodes[i].in_before = true;
        own.resize(tree.nodes.len(), Flow::default());
        own[i].alloc_before += e.alloc;
        if let Kind::File { chunks } = &e.kind {
            let (kept, left, freed) = classify(a, chunks, &side_b.ids_at(&e.path), &side_b);
            own[i].kept_before += kept;
            own[i].left += left;
            own[i].freed += freed;
        }
    }
    for e in &b.entries {
        let i = tree.node(&e.path, matches!(e.kind, Kind::Dir));
        tree.nodes[i].in_after = true;
        tree.nodes[i].is_dir = matches!(e.kind, Kind::Dir);
        own.resize(tree.nodes.len(), Flow::default());
        own[i].alloc_after += e.alloc;
        if let Kind::File { chunks } = &e.kind {
            let (kept, copied, new) = classify(b, chunks, &side_a.ids_at(&e.path), &side_a);
            own[i].kept += kept;
            own[i].copied += copied;
            own[i].new += new;
        }
    }

    // Roll up. Children were always created after their parents, so walking
    // the nodes backwards visits every child before its parent.
    let mut nodes = tree.nodes;
    for i in (0..nodes.len()).rev() {
        let mut total = own[i];
        for &c in &nodes[i].children {
            total.add(&nodes[c].flow);
        }
        nodes[i].flow = total;
    }
    for i in 0..nodes.len() {
        let mut children = std::mem::take(&mut nodes[i].children);
        children.sort_by(|&x, &y| nodes[x].path.cmp(&nodes[y].path));
        nodes[i].children = children;
    }

    Ok(Diff {
        nodes,
        renames: renames(a, &side_a, b, &side_b),
        before: a.totals(),
        after: b.totals(),
    })
}

/// The chunks of a non-empty file whose path the other snapshot lacks.
fn only_in<'a>(e: &'a Entry, other: &Side<'_>) -> Option<&'a [u32]> {
    match &e.kind {
        Kind::File { chunks } if e.size > 0 && !other.by_path.contains_key(&e.path[..]) => Some(chunks),
        _ => None,
    }
}

/// Files that exist only in B whose exact content was in a file that exists
/// only in A.
fn renames(a: &Snapshot, side_a: &Side<'_>, b: &Snapshot, side_b: &Side<'_>) -> Vec<Rename> {
    let mut gone: HashMap<[u8; 32], Vec<&Entry>> = HashMap::new();
    for e in &a.entries {
        if let Some(chunks) = only_in(e, side_b) {
            gone.entry(file_digest(a, chunks)).or_default().push(e);
        }
    }
    // Several identical files can vanish and reappear; pair them in path
    // order so the output is stable.
    for list in gone.values_mut() {
        list.reverse();
    }
    let mut out = Vec::new();
    for e in &b.entries {
        let from = only_in(e, side_a)
            .and_then(|chunks| gone.get_mut(&file_digest(b, chunks)))
            .and_then(Vec::pop);
        if let Some(from) = from {
            out.push(Rename {
                from: from.path.clone(),
                to: e.path.clone(),
                size: e.size,
            });
        }
    }
    out.sort_by(|x, y| y.size.cmp(&x.size).then_with(|| x.to.cmp(&y.to)));
    out
}
