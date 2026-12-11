//! The `whither` binary, end to end.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn whither(args: &[&dyn AsRef<std::ffi::OsStr>]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_whither"));
    for a in args {
        cmd.arg(a);
    }
    cmd.output().unwrap()
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("whither-cli-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    fn path(&self, p: &str) -> PathBuf {
        self.0.join(p)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn fill(dir: &Path, seed: u8) {
    fs::create_dir_all(dir.join("data")).unwrap();
    let blob: Vec<u8> = (0..400_000u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8 ^ seed)
        .collect();
    fs::write(dir.join("data/blob"), &blob).unwrap();
    fs::write(dir.join("data/blob.bak"), &blob).unwrap();
}

#[test]
fn snap_show_diff_dupes() {
    let t = TempDir::new("flow");
    let tree = t.path("tree");
    fill(&tree, 0);
    let a = t.path("a.snap");
    let o = whither(&[&"snap", &tree, &"-o", &a, &"--avg", &"4K"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));

    let o = whither(&[&"show", &a]);
    assert!(o.status.success());
    assert!(stdout(&o).contains("2 files, 2 directories"), "{}", stdout(&o));

    fs::write(tree.join("data/extra"), vec![7u8; 50_000]).unwrap();
    // The directory is scanned with the snapshot's 4 KiB parameters.
    let svg = t.path("change.svg");
    let o = whither(&[&"diff", &a, &tree, &"--svg", &svg]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let text = stdout(&o);
    assert!(text.contains("grew by 48.8 KiB"), "{text}");
    assert!(text.contains("extra"), "{text}");
    let drawing = fs::read_to_string(&svg).unwrap();
    assert!(drawing.starts_with("<svg") && drawing.trim_end().ends_with("</svg>"));

    let o = whither(&[&"dupes", &tree, &"--avg", &"4K"]);
    assert!(o.status.success());
    assert!(stdout(&o).contains("2 copies of 391 KiB"), "{}", stdout(&o));
}

#[test]
fn bad_input_exits_2() {
    let t = TempDir::new("bad");
    let junk = t.path("junk.snap");
    fs::write(&junk, b"WHTR\x01 this is not a snapshot").unwrap();
    let o = whither(&[&"show", &junk]);
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&o.stderr).contains("checksum"));

    let o = whither(&[&"snap", &t.path("missing"), &"-o", &t.path("x.snap")]);
    assert_eq!(o.status.code(), Some(2));

    let o = whither(&[&"snap", &t.0, &"-o", &t.path("x.snap"), &"--avg", &"3000"]);
    assert_eq!(o.status.code(), Some(2));
}

#[test]
fn snapshots_with_different_sizes_are_refused() {
    let t = TempDir::new("mismatch");
    let tree = t.path("tree");
    fill(&tree, 1);
    let (a, b) = (t.path("a.snap"), t.path("b.snap"));
    assert!(whither(&[&"snap", &tree, &"-o", &a, &"--avg", &"4K"]).status.success());
    assert!(whither(&[&"snap", &tree, &"-o", &b]).status.success());
    let o = whither(&[&"diff", &a, &b]);
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&o.stderr).contains("different chunking parameters"));
}
