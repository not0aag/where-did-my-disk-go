//! Walking a directory tree and chunking every file in it.
//!
//! The walk itself is serial and sorted, so two scans of an unchanged tree
//! produce the same snapshot. Reading and hashing files is where the time
//! goes, and that part runs on all cores with rayon.

use std::collections::HashMap;
use std::fs::{self, File, Metadata};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rayon::prelude::*;

use crate::cdc::{Chunker, Params};
use crate::snapshot::{Chunk, ChunkId, Entry, Kind, Snapshot};

/// Settings for a scan.
#[derive(Clone, Copy, Debug, Default)]
pub struct Options {
    /// Chunking parameters.
    pub params: Params,
    /// Do not descend into directories on other filesystems, like `du -x`.
    /// Ignored where the platform does not report a device number.
    pub one_file_system: bool,
}

/// A finished scan: the snapshot and anything that went wrong on the way.
#[derive(Debug)]
pub struct Scan {
    /// What was seen.
    pub snapshot: Snapshot,
    /// One line per path that could not be read. Those paths are in the
    /// snapshot as [`Kind::Unreadable`].
    pub warnings: Vec<String>,
}

/// What the walk learns about a path before any file is opened.
struct Seen {
    path: Vec<u8>,
    abs: PathBuf,
    kind: SeenKind,
    size: u64,
    alloc: u64,
    dev: Option<u64>,
    inode: Option<(u64, u64)>,
}

enum SeenKind {
    Dir,
    File,
    Symlink,
    Special,
    Unreadable(String),
}

#[cfg(unix)]
mod platform {
    use std::ffi::OsStr;
    use std::fs::Metadata;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::MetadataExt;

    pub fn name_bytes(name: &OsStr) -> Vec<u8> {
        name.as_bytes().to_vec()
    }

    /// Allocated bytes. `st_blocks` is in 512-byte units on every Unix,
    /// whatever the filesystem's block size.
    pub fn alloc(meta: &Metadata) -> u64 {
        meta.blocks() * 512
    }

    pub fn device(meta: &Metadata) -> Option<u64> {
        Some(meta.dev())
    }

    /// Device and inode, but only for files with more than one name; for the
    /// rest there is nothing to deduplicate and no reason to remember them.
    pub fn shared_inode(meta: &Metadata) -> Option<(u64, u64)> {
        (meta.nlink() > 1).then(|| (meta.dev(), meta.ino()))
    }
}

#[cfg(not(unix))]
mod platform {
    use std::ffi::OsStr;
    use std::fs::Metadata;

    pub fn name_bytes(name: &OsStr) -> Vec<u8> {
        name.to_string_lossy().into_owned().into_bytes()
    }

    /// Stable Rust has no allocated size off Unix, so report none rather
    /// than a guess.
    pub fn alloc(_meta: &Metadata) -> u64 {
        0
    }

    pub fn device(_meta: &Metadata) -> Option<u64> {
        None
    }

    pub fn shared_inode(_meta: &Metadata) -> Option<(u64, u64)> {
        None
    }
}

fn seen(path: Vec<u8>, abs: PathBuf, meta: &Metadata) -> Seen {
    let ft = meta.file_type();
    let kind = if ft.is_dir() {
        SeenKind::Dir
    } else if ft.is_file() {
        SeenKind::File
    } else if ft.is_symlink() {
        SeenKind::Symlink
    } else {
        SeenKind::Special
    };
    let inode = if ft.is_file() {
        platform::shared_inode(meta)
    } else {
        None
    };
    Seen {
        path,
        abs,
        kind,
        size: meta.len(),
        alloc: platform::alloc(meta),
        dev: platform::device(meta),
        inode,
    }
}

fn walk(root: &Path, one_fs: bool) -> io::Result<Vec<Seen>> {
    let meta = fs::metadata(root)?;
    if !meta.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is not a directory", root.display()),
        ));
    }
    let mut out = vec![seen(Vec::new(), root.to_path_buf(), &meta)];
    let root_dev = out[0].dev;
    let mut stack = vec![0usize];
    while let Some(i) = stack.pop() {
        let listing = fs::read_dir(&out[i].abs).and_then(|it| it.collect::<io::Result<Vec<_>>>());
        let mut children = match listing {
            Ok(children) => children,
            // Without its root listing there is nothing to snapshot.
            Err(e) if i == 0 => return Err(e),
            Err(e) => {
                out[i].kind = SeenKind::Unreadable(e.to_string());
                continue;
            }
        };
        children.sort_by_key(|d| d.file_name());
        let mut subdirs = Vec::new();
        for child in children {
            let mut path = out[i].path.clone();
            if !path.is_empty() {
                path.push(b'/');
            }
            path.extend(platform::name_bytes(&child.file_name()));
            let abs = child.path();
            let f = match child.metadata() {
                Ok(meta) => seen(path, abs, &meta),
                Err(e) => {
                    let kind = SeenKind::Unreadable(e.to_string());
                    Seen {
                        path,
                        abs,
                        kind,
                        size: 0,
                        alloc: 0,
                        dev: None,
                        inode: None,
                    }
                }
            };
            let descend = matches!(f.kind, SeenKind::Dir) && (!one_fs || f.dev == root_dev);
            out.push(f);
            if descend {
                subdirs.push(out.len() - 1);
            }
        }
        // Pushed in reverse so the walk visits children in name order.
        stack.extend(subdirs.into_iter().rev());
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

/// A file's chunks in order: id and length.
type ChunkList = Vec<(ChunkId, u32)>;

fn chunk_file(chunker: &Chunker, path: &Path) -> io::Result<ChunkList> {
    let mut list = Vec::new();
    chunker.read(File::open(path)?, |data| {
        let hash = blake3::hash(data);
        let mut id = [0u8; 16];
        id.copy_from_slice(&hash.as_bytes()[..16]);
        list.push((id, data.len() as u32));
    })?;
    Ok(list)
}

/// Scan `root` and everything under it. Symbolic links are recorded and not
/// followed. Paths that cannot be read become warnings, not errors; only a
/// root that cannot be read at all fails the scan.
pub fn scan(root: &Path, options: Options) -> io::Result<Scan> {
    let chunker = Chunker::new(options.params).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    let created = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let seen = walk(root, options.one_file_system)?;

    // Hard links: the first name in path order owns the bytes.
    let mut owner: HashMap<(u64, u64), u32> = HashMap::new();
    let mut link_target: Vec<Option<u32>> = vec![None; seen.len()];
    for (i, f) in seen.iter().enumerate() {
        if let (Some(key), SeenKind::File) = (f.inode, &f.kind) {
            match owner.get(&key) {
                Some(&first) => link_target[i] = Some(first),
                None => {
                    owner.insert(key, i as u32);
                }
            }
        }
    }

    let contents: Vec<Option<io::Result<ChunkList>>> = seen
        .par_iter()
        .zip(&link_target)
        .map(|(f, link)| match (&f.kind, link) {
            (SeenKind::File, None) => Some(chunk_file(&chunker, &f.abs)),
            _ => None,
        })
        .collect();

    let mut chunks: Vec<Chunk> = Vec::new();
    let mut index: HashMap<ChunkId, u32> = HashMap::new();
    let mut entries = Vec::with_capacity(seen.len());
    let mut warnings = Vec::new();
    for ((f, content), link) in seen.into_iter().zip(contents).zip(link_target) {
        let (kind, size) = match (f.kind, content, link) {
            (SeenKind::Dir, ..) => (Kind::Dir, f.size),
            (SeenKind::Symlink, ..) => (Kind::Symlink, f.size),
            (SeenKind::Special, ..) => (Kind::Special, 0),
            (SeenKind::File, _, Some(target)) => (Kind::HardLink { target }, f.size),
            (SeenKind::File, Some(Ok(list)), None) => {
                let mut size = 0u64;
                let ids = list
                    .into_iter()
                    .map(|(id, len)| {
                        size += u64::from(len);
                        *index.entry(id).or_insert_with(|| {
                            chunks.push(Chunk { id, len });
                            (chunks.len() - 1) as u32
                        })
                    })
                    .collect();
                (Kind::File { chunks: ids }, size)
            }
            (SeenKind::File, Some(Err(e)), None) => {
                warnings.push(format!("{}: {e}", f.abs.display()));
                (Kind::Unreadable, f.size)
            }
            (SeenKind::Unreadable(e), ..) => {
                warnings.push(format!("{}: {e}", f.abs.display()));
                (Kind::Unreadable, f.size)
            }
            // Every file without a link target was given to the chunker.
            (SeenKind::File, None, None) => unreachable!("file was not chunked"),
        };
        // A link's own name takes no space: `du` counts the inode once.
        let alloc = if matches!(kind, Kind::HardLink { .. }) {
            0
        } else {
            f.alloc
        };
        entries.push(Entry {
            path: f.path,
            size,
            alloc,
            kind,
        });
    }

    let snapshot = Snapshot {
        root: root.display().to_string(),
        created,
        params: chunker.params(),
        chunks,
        entries,
    };
    Ok(Scan { snapshot, warnings })
}
