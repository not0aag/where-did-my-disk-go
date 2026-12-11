//! Scanning real directories and diffing the results.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};

use whither::cdc::Params;
use whither::diff::diff;
use whither::scan::{Options, scan};
use whither::snapshot::{Kind, Snapshot};

/// A fresh directory under the system temp dir, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("whither-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn noise(len: usize, mut seed: u64) -> Vec<u8> {
    (0..len)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 24) as u8
        })
        .collect()
}

fn options() -> Options {
    // Small chunks so small test files still have several.
    Options {
        params: Params::with_avg(4096).unwrap(),
        one_file_system: false,
    }
}

fn build(root: &Path) {
    fs::create_dir_all(root.join("photos/2025")).unwrap();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("photos/2025/beach.raw"), noise(300_000, 1)).unwrap();
    fs::write(root.join("photos/2025/beach-copy.raw"), noise(300_000, 1)).unwrap();
    fs::write(root.join("src/big.log"), noise(500_000, 2)).unwrap();
    fs::write(root.join("src/empty"), b"").unwrap();
    fs::write(root.join("notes.txt"), b"buy milk\n").unwrap();
}

fn entry<'a>(s: &'a Snapshot, path: &str) -> &'a whither::snapshot::Entry {
    s.entries
        .iter()
        .find(|e| e.path == path.as_bytes())
        .unwrap_or_else(|| panic!("no entry {path}"))
}

#[test]
fn a_scan_sees_everything_once() {
    let dir = TempDir::new("everything");
    build(&dir.0);
    let s = scan(&dir.0, options()).unwrap();
    assert!(s.warnings.is_empty(), "{:?}", s.warnings);
    let s = s.snapshot;
    let t = s.totals();
    assert_eq!((t.files, t.dirs), (5, 4));
    assert_eq!(t.size, 300_000 * 2 + 500_000 + 9);
    // The copy adds no distinct chunks.
    assert_eq!(t.unique, 300_000 + 500_000 + 9);
    assert!(matches!(entry(&s, "src/empty").kind, Kind::File { ref chunks } if chunks.is_empty()));
    assert_eq!(Snapshot::decode(&s.encode()).unwrap(), s);
}

#[test]
fn scanning_twice_gives_the_same_snapshot() {
    let dir = TempDir::new("twice");
    build(&dir.0);
    let mut a = scan(&dir.0, options()).unwrap().snapshot;
    let b = scan(&dir.0, options()).unwrap().snapshot;
    a.created = b.created;
    assert_eq!(a.encode(), b.encode());
}

#[test]
fn the_diff_says_what_happened() {
    let dir = TempDir::new("diff");
    build(&dir.0);
    let before = scan(&dir.0, options()).unwrap().snapshot;

    // A rename, an edit near the start of a big file, a deletion and a new file.
    fs::create_dir_all(dir.0.join("archive")).unwrap();
    fs::rename(dir.0.join("photos/2025/beach.raw"), dir.0.join("archive/beach.raw")).unwrap();
    let mut log = fs::read(dir.0.join("src/big.log")).unwrap();
    log.splice(1000..1000, *b"inserted line\n");
    fs::write(dir.0.join("src/big.log"), &log).unwrap();
    fs::remove_file(dir.0.join("notes.txt")).unwrap();
    fs::write(dir.0.join("src/new.bin"), noise(200_000, 3)).unwrap();

    let after = scan(&dir.0, options()).unwrap().snapshot;
    let d = diff(&before, &after).unwrap();
    let root = d.nodes[0].flow;
    assert_eq!(root.growth(), 14 + 200_000 - 9);

    // The insertion disturbs at most a couple of the log's chunks.
    let log = d.nodes.iter().find(|n| n.path == b"src/big.log").unwrap().flow;
    assert!(log.kept > 480_000, "{log:?}");
    assert!(log.new < 20_000, "{log:?}");
    // Freed: the note, and the log chunks the insertion replaced.
    assert_eq!(root.freed, 9 + log.freed);

    // The moved photo is all copied: its content was elsewhere before.
    let moved = d.nodes.iter().find(|n| n.path == b"archive/beach.raw").unwrap();
    assert_eq!((moved.flow.copied, moved.flow.new), (300_000, 0));
    let photos = d.nodes.iter().find(|n| n.path == b"photos").unwrap();
    assert_eq!(photos.flow.left, 300_000);
    assert_eq!(photos.flow.freed, 0);

    assert_eq!(d.renames.len(), 1);
    assert_eq!(d.renames[0].from, b"photos/2025/beach.raw");
    assert_eq!(d.renames[0].to, b"archive/beach.raw");

    // The new file is new.
    let new = d.nodes.iter().find(|n| n.path == b"src/new.bin").unwrap();
    assert_eq!(new.flow.new, 200_000);
    assert!(!new.in_before && new.in_after);
}

#[test]
fn different_parameters_cannot_be_compared() {
    let dir = TempDir::new("params");
    build(&dir.0);
    let a = scan(&dir.0, options()).unwrap().snapshot;
    let b = scan(&dir.0, Options::default()).unwrap().snapshot;
    assert!(diff(&a, &b).is_err());
}

#[test]
fn a_file_is_not_a_root() {
    let dir = TempDir::new("notdir");
    fs::write(dir.0.join("f"), b"x").unwrap();
    assert!(scan(&dir.0.join("f"), options()).is_err());
    assert!(scan(&dir.0.join("missing"), options()).is_err());
}

#[cfg(unix)]
mod unix {
    use super::*;

    #[test]
    fn hard_links_count_once_and_symlinks_are_not_followed() {
        let dir = TempDir::new("links");
        build(&dir.0);
        fs::hard_link(dir.0.join("src/big.log"), dir.0.join("big-link.log")).unwrap();
        std::os::unix::fs::symlink(dir.0.join("photos"), dir.0.join("photos-link")).unwrap();
        let s = scan(&dir.0, options()).unwrap().snapshot;
        // `big-link.log` sorts before `src/big.log`, so it owns the bytes.
        assert!(matches!(entry(&s, "big-link.log").kind, Kind::File { .. }));
        assert!(matches!(entry(&s, "src/big.log").kind, Kind::HardLink { .. }));
        assert_eq!(entry(&s, "src/big.log").alloc, 0);
        assert!(matches!(entry(&s, "photos-link").kind, Kind::Symlink));
        assert!(!s.entries.iter().any(|e| e.path.starts_with(b"photos-link/")));
        assert_eq!(s.totals().size, 300_000 * 2 + 500_000 + 9);
    }

    #[test]
    fn unreadable_files_are_warnings() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new("perm");
        build(&dir.0);
        let secret = dir.0.join("src/secret");
        fs::write(&secret, b"hidden").unwrap();
        fs::set_permissions(&secret, fs::Permissions::from_mode(0o000)).unwrap();
        if fs::read(&secret).is_ok() {
            // Running as root: permissions do not apply, nothing to test.
            return;
        }
        let s = scan(&dir.0, options()).unwrap();
        assert_eq!(s.warnings.len(), 1);
        assert!(matches!(entry(&s.snapshot, "src/secret").kind, Kind::Unreadable));
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use std::io::{Seek, SeekFrom, Write};
    use std::os::unix::ffi::OsStrExt;
    use std::process::Command;

    /// Linux only: APFS on macOS refuses names that are not UTF-8.
    #[test]
    fn names_need_not_be_utf8() {
        let dir = TempDir::new("bytes");
        let name = std::ffi::OsStr::from_bytes(b"caf\xe9.txt");
        fs::write(dir.0.join(name), b"latin-1").unwrap();
        let s = scan(&dir.0, options()).unwrap().snapshot;
        assert!(s.entries.iter().any(|e| e.path == b"caf\xe9.txt"));
        assert_eq!(Snapshot::decode(&s.encode()).unwrap(), s);
    }

    #[test]
    fn sparse_files_have_small_allocations() {
        let dir = TempDir::new("sparse");
        let mut f = fs::File::create(dir.0.join("sparse")).unwrap();
        f.seek(SeekFrom::Start(64 << 20)).unwrap();
        f.write_all(b"end").unwrap();
        drop(f);
        let s = scan(&dir.0, options()).unwrap().snapshot;
        let e = entry(&s, "sparse");
        assert_eq!(e.size, (64 << 20) + 3);
        assert!(e.alloc < 1 << 20, "allocated {}", e.alloc);
        // 64 MiB of zeros is one chunk, repeated at the maximum size.
        assert_eq!(s.chunks.len(), 2);
    }

    #[test]
    fn allocated_bytes_agree_with_du() {
        let dir = TempDir::new("du");
        build(&dir.0);
        fs::hard_link(dir.0.join("src/big.log"), dir.0.join("src/again.log")).unwrap();
        let Ok(out) = Command::new("du").arg("-s").arg("-B1").arg(&dir.0).output() else {
            return;
        };
        let text = String::from_utf8(out.stdout).unwrap();
        let du: u64 = text.split_whitespace().next().unwrap().parse().unwrap();
        let s = scan(&dir.0, options()).unwrap().snapshot;
        assert_eq!(s.totals().alloc, du);
    }
}
