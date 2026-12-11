//! The snapshot: what a scan saw, and its on-disk format.
//!
//! A snapshot lists every directory, file and link under a root, with the
//! apparent and allocated size of each, and for every regular file the
//! sequence of chunks it is made of. Chunks are identified by the first 16
//! bytes of their BLAKE3 hash and stored once in a chunk table, so a snapshot
//! of a tree is much smaller than the tree (about 20 bytes per 64 KiB chunk
//! plus the paths).
//!
//! # Format, version 1
//!
//! All integers are unsigned LEB128 varints unless a width is given.
//!
//! ```text
//! magic        "WHTR"
//! version      u8 = 1
//! params       min, avg, max, then level as u8
//! created      seconds since the Unix epoch
//! root         length, then UTF-8 bytes (for display only)
//! chunks       count, then per chunk: 16-byte id, length
//! entries      count, then per entry, sorted by path:
//!                bytes shared with the previous path, suffix length, suffix
//!                kind u8: 0 dir, 1 file, 2 hard link, 3 symlink, 4 unreadable,
//!                         5 special (socket, fifo, device)
//!                apparent size, allocated size
//!                file:      chunk count, then that many chunk-table indices
//!                hard link: index of the earlier entry it shares an inode with
//! checksum     32-byte BLAKE3 of everything above
//! ```
//!
//! Decoding checks the checksum before anything else, and then every
//! invariant the rest of the program relies on, so a damaged or hostile file
//! gives an error instead of a panic or a wrong answer.

use std::fmt;
use std::io;
use std::path::Path;

use crate::cdc::Params;

/// A chunk's identity: the first 16 bytes of its BLAKE3 hash.
pub type ChunkId = [u8; 16];

/// One entry of the chunk table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chunk {
    /// Truncated BLAKE3 hash of the chunk's bytes.
    pub id: ChunkId,
    /// Length of the chunk in bytes.
    pub len: u32,
}

/// What kind of thing an entry is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A directory. Its sizes are those of the directory itself, not its contents.
    Dir,
    /// A regular file and the chunks it is made of, as indices into
    /// [`Snapshot::chunks`].
    File {
        /// Chunk-table indices, in file order.
        chunks: Vec<u32>,
    },
    /// Another name for a file seen earlier (same device and inode). Its
    /// bytes are counted once, at the target.
    HardLink {
        /// Index of the entry this one shares an inode with.
        target: u32,
    },
    /// A symbolic link. Not followed.
    Symlink,
    /// A socket, fifo or device node. Recorded, never read.
    Special,
    /// Something that could not be read. Sizes come from its metadata.
    Unreadable,
}

/// One path under the root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Path relative to the root, components joined with `/`. The root
    /// itself is the empty path. Raw bytes, since file names need not be UTF-8.
    pub path: Vec<u8>,
    /// Apparent size in bytes (what `ls -l` shows). For a file this is the
    /// number of bytes that were read and chunked.
    pub size: u64,
    /// Bytes allocated on disk (what `du` counts). Zero where the platform
    /// does not say.
    pub alloc: u64,
    /// What it is.
    pub kind: Kind,
}

impl Entry {
    /// The path for printing, with invalid UTF-8 replaced.
    pub fn display(&self) -> String {
        display_path(&self.path)
    }
}

/// A path for printing: invalid UTF-8 replaced, and the root shown as `.`.
pub fn display_path(path: &[u8]) -> String {
    if path.is_empty() {
        ".".to_string()
    } else {
        String::from_utf8_lossy(path).into_owned()
    }
}

/// Everything a scan saw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    /// The directory that was scanned, as given. For display only.
    pub root: String,
    /// When the scan started, in seconds since the Unix epoch.
    pub created: u64,
    /// The chunking parameters. Chunk ids are only comparable between
    /// snapshots with equal parameters.
    pub params: Params,
    /// Every distinct chunk, each once.
    pub chunks: Vec<Chunk>,
    /// Every entry, sorted by path.
    pub entries: Vec<Entry>,
}

const MAGIC: &[u8; 4] = b"WHTR";
const VERSION: u8 = 1;

/// Why a snapshot could not be read.
#[derive(Debug)]
pub enum Error {
    /// The file could not be read at all.
    Io(io::Error),
    /// Not a snapshot: the magic bytes are wrong.
    NotASnapshot,
    /// A snapshot from a newer (or unknown) version of the format.
    Version(u8),
    /// The checksum does not match: the file was truncated or changed.
    Checksum,
    /// The checksum matched but the contents break a rule of the format.
    Malformed(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::NotASnapshot => f.write_str("not a whither snapshot"),
            Error::Version(v) => write!(f, "snapshot format version {v}, this build reads version {VERSION}"),
            Error::Checksum => f.write_str("checksum mismatch: the snapshot is truncated or damaged"),
            Error::Malformed(why) => write!(f, "malformed snapshot: {why}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Io(e)
    }
}

fn put(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push(v as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

struct Reader<'a> {
    buf: &'a [u8],
}

impl Reader<'_> {
    fn byte(&mut self) -> Result<u8, Error> {
        let (&b, rest) = self
            .buf
            .split_first()
            .ok_or(Error::Malformed("unexpected end of data"))?;
        self.buf = rest;
        Ok(b)
    }

    fn bytes(&mut self, n: u64) -> Result<&[u8], Error> {
        let n = usize::try_from(n).map_err(|_| Error::Malformed("length out of range"))?;
        if n > self.buf.len() {
            return Err(Error::Malformed("unexpected end of data"));
        }
        let (head, rest) = self.buf.split_at(n);
        self.buf = rest;
        Ok(head)
    }

    fn varint(&mut self) -> Result<u64, Error> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let b = self.byte()?;
            let bits = u64::from(b & 0x7f);
            if shift == 63 && bits > 1 {
                return Err(Error::Malformed("varint overflows 64 bits"));
            }
            v |= bits << shift;
            if b & 0x80 == 0 {
                return Ok(v);
            }
        }
        Err(Error::Malformed("varint overflows 64 bits"))
    }

    fn u32(&mut self) -> Result<u32, Error> {
        u32::try_from(self.varint()?).map_err(|_| Error::Malformed("value out of range"))
    }

    /// A count of items that each take at least `min_bytes`, checked against
    /// what is left so a corrupt count cannot ask for a huge allocation.
    fn count(&mut self, min_bytes: usize) -> Result<usize, Error> {
        let n = self.varint()?;
        match usize::try_from(n) {
            Ok(n) if n.saturating_mul(min_bytes) <= self.buf.len() => Ok(n),
            _ => Err(Error::Malformed("count larger than the data")),
        }
    }
}

impl Snapshot {
    /// Encode to the version 1 format.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64 + self.chunks.len() * 20 + self.entries.len() * 24);
        out.extend_from_slice(MAGIC);
        out.push(VERSION);
        let p = self.params;
        for v in [p.min, p.avg, p.max] {
            put(&mut out, u64::from(v));
        }
        out.push(p.level);
        put(&mut out, self.created);
        put(&mut out, self.root.len() as u64);
        out.extend_from_slice(self.root.as_bytes());
        put(&mut out, self.chunks.len() as u64);
        for c in &self.chunks {
            out.extend_from_slice(&c.id);
            put(&mut out, u64::from(c.len));
        }
        put(&mut out, self.entries.len() as u64);
        let mut prev: &[u8] = &[];
        for e in &self.entries {
            let shared = prev.iter().zip(&e.path).take_while(|(a, b)| a == b).count();
            put(&mut out, shared as u64);
            put(&mut out, (e.path.len() - shared) as u64);
            out.extend_from_slice(&e.path[shared..]);
            let tag = match e.kind {
                Kind::Dir => 0,
                Kind::File { .. } => 1,
                Kind::HardLink { .. } => 2,
                Kind::Symlink => 3,
                Kind::Unreadable => 4,
                Kind::Special => 5,
            };
            out.push(tag);
            put(&mut out, e.size);
            put(&mut out, e.alloc);
            match &e.kind {
                Kind::File { chunks } => {
                    put(&mut out, chunks.len() as u64);
                    for &c in chunks {
                        put(&mut out, u64::from(c));
                    }
                }
                Kind::HardLink { target } => put(&mut out, u64::from(*target)),
                _ => {}
            }
            prev = &e.path;
        }
        let sum = blake3::hash(&out);
        out.extend_from_slice(sum.as_bytes());
        out
    }

    /// Decode and validate. See the module documentation for what is checked.
    pub fn decode(data: &[u8]) -> Result<Snapshot, Error> {
        if data.len() < MAGIC.len() || &data[..4] != MAGIC {
            return Err(Error::NotASnapshot);
        }
        match data.get(4) {
            Some(&VERSION) => {}
            Some(&v) => return Err(Error::Version(v)),
            None => return Err(Error::Checksum),
        }
        if data.len() < 5 + 32 {
            return Err(Error::Checksum);
        }
        let (body, sum) = data.split_at(data.len() - 32);
        if blake3::hash(body).as_bytes() != sum {
            return Err(Error::Checksum);
        }
        let mut r = Reader { buf: &body[5..] };
        let (min, avg, max) = (r.u32()?, r.u32()?, r.u32()?);
        let level = r.byte()?;
        let params = Params { min, avg, max, level }
            .validate()
            .map_err(|_| Error::Malformed("invalid chunking parameters"))?;
        let created = r.varint()?;
        let root_len = r.varint()?;
        let root = std::str::from_utf8(r.bytes(root_len)?).map_err(|_| Error::Malformed("root is not UTF-8"))?;
        let root = root.to_string();

        let n_chunks = r.count(17)?;
        let mut chunks = Vec::with_capacity(n_chunks);
        for _ in 0..n_chunks {
            let mut id = [0u8; 16];
            id.copy_from_slice(r.bytes(16)?);
            let len = r.u32()?;
            if len == 0 || len > params.max {
                return Err(Error::Malformed("chunk length outside the chunking parameters"));
            }
            chunks.push(Chunk { id, len });
        }

        let n_entries = r.count(5)?;
        let mut entries: Vec<Entry> = Vec::with_capacity(n_entries);
        for i in 0..n_entries {
            let shared = usize::try_from(r.varint()?).map_err(|_| Error::Malformed("length out of range"))?;
            let prev = entries.last().map_or(&[][..], |e| &e.path[..]);
            if shared > prev.len() {
                return Err(Error::Malformed("path shares more bytes than the previous path has"));
            }
            let mut path = prev[..shared].to_vec();
            let suffix_len = r.varint()?;
            path.extend_from_slice(r.bytes(suffix_len)?);
            if i > 0 && path.as_slice() <= prev {
                return Err(Error::Malformed("entries are not sorted by path"));
            }
            if i == 0 && !path.is_empty() {
                return Err(Error::Malformed("the first entry must be the root"));
            }
            let tag = r.byte()?;
            let size = r.varint()?;
            let alloc = r.varint()?;
            let kind = match tag {
                0 => Kind::Dir,
                1 => {
                    let n = r.count(1)?;
                    let mut list = Vec::with_capacity(n);
                    let mut total = 0u64;
                    for _ in 0..n {
                        let c = r.u32()?;
                        let chunk = chunks
                            .get(c as usize)
                            .ok_or(Error::Malformed("chunk index out of range"))?;
                        total += u64::from(chunk.len);
                        list.push(c);
                    }
                    if total != size {
                        return Err(Error::Malformed("file size differs from the sum of its chunks"));
                    }
                    Kind::File { chunks: list }
                }
                2 => {
                    let target = r.u32()?;
                    match entries.get(target as usize) {
                        Some(Entry {
                            kind: Kind::File { .. },
                            ..
                        }) => Kind::HardLink { target },
                        _ => return Err(Error::Malformed("hard link does not point at an earlier file")),
                    }
                }
                3 => Kind::Symlink,
                4 => Kind::Unreadable,
                5 => Kind::Special,
                _ => return Err(Error::Malformed("unknown entry kind")),
            };
            entries.push(Entry {
                path,
                size,
                alloc,
                kind,
            });
        }
        if !r.buf.is_empty() {
            return Err(Error::Malformed("trailing bytes after the last entry"));
        }
        if !matches!(entries.first(), Some(Entry { kind: Kind::Dir, .. })) {
            return Err(Error::Malformed("the root entry must be a directory"));
        }
        Ok(Snapshot {
            root,
            created,
            params,
            chunks,
            entries,
        })
    }

    /// Read and decode a snapshot file.
    pub fn load(path: &Path) -> Result<Snapshot, Error> {
        Snapshot::decode(&std::fs::read(path)?)
    }

    /// Encode and write a snapshot file.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        std::fs::write(path, self.encode())
    }

    /// Totals over the whole snapshot.
    pub fn totals(&self) -> Totals {
        let mut t = Totals::default();
        let mut seen = vec![false; self.chunks.len()];
        for e in &self.entries {
            t.alloc += e.alloc;
            match &e.kind {
                Kind::File { chunks } => {
                    t.files += 1;
                    t.size += e.size;
                    for &c in chunks {
                        if !std::mem::replace(&mut seen[c as usize], true) {
                            t.unique += u64::from(self.chunks[c as usize].len);
                        }
                    }
                }
                Kind::Dir => t.dirs += 1,
                Kind::HardLink { .. } => t.hardlinks += 1,
                Kind::Symlink | Kind::Special => t.other += 1,
                Kind::Unreadable => t.unreadable += 1,
            }
        }
        t
    }
}

/// Counts and byte totals for a snapshot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Totals {
    /// Regular files, hard links not included.
    pub files: u64,
    /// Directories, the root included.
    pub dirs: u64,
    /// Extra names for files already counted.
    pub hardlinks: u64,
    /// Symbolic links, sockets, fifos and device nodes.
    pub other: u64,
    /// Entries that could not be read.
    pub unreadable: u64,
    /// Sum of file sizes, each inode once.
    pub size: u64,
    /// Sum of allocated bytes over all entries, each inode once.
    pub alloc: u64,
    /// Bytes in distinct chunks: what a store that deduplicates by chunk
    /// would need for the file contents.
    pub unique: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn sample() -> Snapshot {
        let chunks = vec![Chunk { id: [1; 16], len: 100 }, Chunk { id: [2; 16], len: 50 }];
        let entry = |path: &str, size, kind| Entry {
            path: path.as_bytes().to_vec(),
            size,
            alloc: 4096,
            kind,
        };
        Snapshot {
            root: "/tmp/x".into(),
            created: 1_765_000_000,
            params: Params::default(),
            chunks,
            entries: vec![
                entry("", 0, Kind::Dir),
                entry("a", 150, Kind::File { chunks: vec![0, 1] }),
                entry("a-copy", 150, Kind::File { chunks: vec![0, 1] }),
                entry("b", 0, Kind::Dir),
                entry("b/link", 150, Kind::HardLink { target: 1 }),
                entry("b/sym", 6, Kind::Symlink),
                entry("b/twice", 200, Kind::File { chunks: vec![0, 0] }),
            ],
        }
    }

    #[test]
    fn round_trip() {
        let s = sample();
        assert_eq!(Snapshot::decode(&s.encode()).unwrap(), s);
    }

    #[test]
    fn totals_count_inodes_and_chunks_once() {
        let t = sample().totals();
        assert_eq!((t.files, t.dirs, t.hardlinks, t.other), (3, 2, 1, 1));
        assert_eq!(t.size, 500);
        assert_eq!(t.unique, 150);
    }

    #[test]
    fn every_truncation_is_an_error() {
        let bytes = sample().encode();
        for n in 0..bytes.len() {
            assert!(Snapshot::decode(&bytes[..n]).is_err(), "truncated to {n} bytes");
        }
    }

    #[test]
    fn every_single_bit_flip_is_an_error() {
        let bytes = sample().encode();
        for i in 0..bytes.len() * 8 {
            let mut b = bytes.clone();
            b[i / 8] ^= 1 << (i % 8);
            assert!(Snapshot::decode(&b).is_err(), "bit {i}");
        }
    }

    /// Re-seal a body with a fresh checksum, to reach the checks that run
    /// after the checksum passes.
    fn sealed(mut body: Vec<u8>) -> Vec<u8> {
        let sum = blake3::hash(&body);
        body.extend_from_slice(sum.as_bytes());
        body
    }

    #[test]
    fn structural_checks_run_after_the_checksum() {
        let s = sample();
        let mut bad = s.clone();
        bad.entries[1].size = 151;
        let e = Snapshot::decode(&bad.encode()).unwrap_err();
        assert!(
            matches!(e, Error::Malformed("file size differs from the sum of its chunks")),
            "{e}"
        );

        let mut bad = s.clone();
        bad.entries[4].kind = Kind::HardLink { target: 3 };
        assert!(matches!(Snapshot::decode(&bad.encode()), Err(Error::Malformed(_))));

        let mut bad = s.clone();
        bad.entries.swap(1, 2);
        assert!(matches!(
            Snapshot::decode(&bad.encode()),
            Err(Error::Malformed("entries are not sorted by path"))
        ));

        let mut bad = s.clone();
        bad.entries[1].kind = Kind::File { chunks: vec![0, 7] };
        assert!(matches!(
            Snapshot::decode(&bad.encode()),
            Err(Error::Malformed("chunk index out of range"))
        ));

        // A chunk count far larger than the data must not allocate.
        let mut body = s.encode();
        body.truncate(body.len() - 32);
        // magic and version, three 3-byte params, level, 5-byte time, root.
        let at = 5 + 3 * 3 + 1 + 5 + 1 + s.root.len();
        assert_eq!(body[at], 2, "chunk count byte");
        let mut huge = body[..at].to_vec();
        huge.extend_from_slice(&[0xff, 0xff, 0xff, 0xff, 0x0f]);
        huge.extend_from_slice(&body[at + 1..]);
        assert!(matches!(
            Snapshot::decode(&sealed(huge)),
            Err(Error::Malformed("count larger than the data"))
        ));
    }

    #[test]
    fn wrong_magic_and_version() {
        let mut b = sample().encode();
        assert!(matches!(
            Snapshot::decode(b"PK\x03\x04 not ours"),
            Err(Error::NotASnapshot)
        ));
        b[4] = 9;
        assert!(matches!(Snapshot::decode(&b), Err(Error::Version(9))));
    }
}
