//! Text output: sizes, the change tree, duplicates and snapshot summaries.

use std::collections::HashMap;
use std::fmt::Write;

use crate::diff::{Diff, Node};
use crate::snapshot::{Kind, Snapshot, display_path};

/// A byte count in binary units with three significant digits: `0 B`,
/// `512 B`, `1.50 KiB`, `12.3 MiB`, `118 GiB`.
pub fn bytes(n: u64) -> String {
    const UNITS: [&str; 6] = ["KiB", "MiB", "GiB", "TiB", "PiB", "EiB"];
    if n < 1024 {
        return format!("{n} B");
    }
    let mut v = n as f64 / 1024.0;
    let mut unit = 0;
    while v >= 1023.5 && unit + 1 < UNITS.len() {
        v /= 1024.0;
        unit += 1;
    }
    let digits = if v < 9.995 {
        2
    } else if v < 99.95 {
        1
    } else {
        0
    };
    format!("{v:.digits$} {}", UNITS[unit])
}

/// A signed byte count, always with its sign: `+1.50 KiB`, `-12.3 MiB`, `0 B`.
pub fn signed(n: i128) -> String {
    let mag = bytes(u64::try_from(n.unsigned_abs()).unwrap_or(u64::MAX));
    match n {
        0 => mag,
        n if n > 0 => format!("+{mag}"),
        _ => format!("-{mag}"),
    }
}

fn percent(part: u64, whole: u64) -> String {
    if whole == 0 {
        "0%".to_string()
    } else {
        format!("{:.0}%", part as f64 * 100.0 / whole as f64)
    }
}

/// How much of the change tree to print.
#[derive(Clone, Copy, Debug)]
pub struct TreeOptions {
    /// Levels below the root.
    pub depth: usize,
    /// Hide paths whose growth and churn are both below this share of the
    /// root's.
    pub min_share: f64,
    /// Most children shown under one directory; the rest are summed in one
    /// line.
    pub max_children: usize,
}

impl Default for TreeOptions {
    fn default() -> Self {
        TreeOptions {
            depth: 6,
            min_share: 0.02,
            max_children: 8,
        }
    }
}

struct Row {
    label: String,
    growth: String,
    detail: String,
}

fn detail(n: &Node) -> String {
    let f = &n.flow;
    let mut parts = Vec::new();
    for (name, v) in [
        ("new", f.new),
        ("copied", f.copied),
        ("freed", f.freed),
        ("moved out", f.left),
    ] {
        if v > 0 {
            parts.push(format!("{name} {}", bytes(v)));
        }
    }
    if !n.is_dir {
        if !n.in_before {
            parts.push("added".into());
        } else if !n.in_after {
            parts.push("deleted".into());
        }
    }
    parts.join(", ")
}

fn significant(n: &Node, root: &Node, share: f64) -> bool {
    let g = n.flow.growth().unsigned_abs() as f64;
    let c = n.flow.churn() as f64;
    let rg = root.flow.growth().unsigned_abs() as f64;
    let rc = root.flow.churn() as f64;
    (g > 0.0 && g >= share * rg) || (c > 0.0 && c >= share * rc)
}

fn walk_tree(d: &Diff, i: usize, prefix: &str, depth: usize, opt: &TreeOptions, rows: &mut Vec<Row>) {
    if depth >= opt.depth {
        return;
    }
    let root = &d.nodes[0];
    let mut kids: Vec<usize> = d.nodes[i].children.clone();
    kids.sort_by(|&x, &y| {
        let (fx, fy) = (&d.nodes[x].flow, &d.nodes[y].flow);
        fy.growth()
            .unsigned_abs()
            .cmp(&fx.growth().unsigned_abs())
            .then(fy.churn().cmp(&fx.churn()))
    });
    let (shown, hidden): (Vec<usize>, Vec<usize>) = kids
        .into_iter()
        .partition(|&k| significant(&d.nodes[k], root, opt.min_share));
    let (shown, overflow) = if shown.len() > opt.max_children {
        (shown[..opt.max_children].to_vec(), shown[opt.max_children..].to_vec())
    } else {
        (shown, Vec::new())
    };
    let rest: Vec<usize> = overflow
        .into_iter()
        .chain(hidden)
        .filter(|&k| d.nodes[k].flow.churn() > 0)
        .collect();
    let n_lines = shown.len() + usize::from(!rest.is_empty() && !shown.is_empty());
    for (pos, &k) in shown.iter().enumerate() {
        let last = pos + 1 == n_lines;
        // Fold chains of single-child directories into one line.
        let mut node = k;
        let mut label = d.nodes[k].name();
        while d.nodes[node].children.len() == 1 && d.nodes[d.nodes[node].children[0]].is_dir {
            node = d.nodes[node].children[0];
            label.push('/');
            label.push_str(&d.nodes[node].name());
        }
        if d.nodes[node].is_dir {
            label.push('/');
        }
        let n = &d.nodes[node];
        rows.push(Row {
            label: format!("{prefix}{}{label}", if last { "└── " } else { "├── " }),
            growth: signed(n.flow.growth()),
            detail: detail(n),
        });
        let next = format!("{prefix}{}", if last { "    " } else { "│   " });
        walk_tree(d, node, &next, depth + 1, opt, rows);
    }
    // A lone "(N more)" line under a directory says nothing its own line
    // did not, so it is only printed next to children that were shown.
    if !rest.is_empty() && !shown.is_empty() {
        let growth: i128 = rest.iter().map(|&k| d.nodes[k].flow.growth()).sum();
        rows.push(Row {
            label: format!("{prefix}└── ({} more)", rest.len()),
            growth: signed(growth),
            detail: String::new(),
        });
    }
}

/// The full text report for a diff.
pub fn diff_report(d: &Diff, before_name: &str, after_name: &str, opt: &TreeOptions) -> String {
    let root = &d.nodes[0];
    let f = &root.flow;
    let mut out = String::new();
    let verb = if f.growth() >= 0 { "grew" } else { "shrank" };
    let _ = writeln!(
        out,
        "{after_name} {verb} by {} since {before_name}: {} to {} of file content, {} on disk.",
        bytes(u64::try_from(f.growth().unsigned_abs()).unwrap_or(u64::MAX)),
        bytes(f.before()),
        bytes(f.after()),
        signed(f.alloc_growth()),
    );
    let _ = writeln!(out);
    let lines = [
        ("new", f.new, "content that was nowhere in the old tree"),
        ("copied", f.copied, "content the old tree had at another path"),
        ("kept", f.kept, "content unchanged at the same path"),
        ("moved out", f.left, "old content that is now at another path"),
        ("freed", f.freed, "old content that is gone"),
    ];
    for (name, v, what) in lines {
        let _ = writeln!(out, "  {name:<10}{:>10}  {what}", bytes(v));
    }

    let mut rows = vec![Row {
        label: ".".into(),
        growth: signed(f.growth()),
        detail: String::new(),
    }];
    walk_tree(d, 0, "", 0, opt, &mut rows);
    let w1 = rows.iter().map(|r| r.label.chars().count()).max().unwrap_or(0);
    let w2 = rows.iter().map(|r| r.growth.len()).max().unwrap_or(0);
    let _ = writeln!(out, "\nWhere it changed:\n");
    for r in &rows {
        let pad = w1 - r.label.chars().count();
        let line = format!("  {}{}  {:>w2$}  {}", r.label, " ".repeat(pad), r.growth, r.detail);
        let _ = writeln!(out, "{}", line.trim_end());
    }

    if !d.renames.is_empty() {
        let total: u64 = d.renames.iter().map(|r| r.size).sum();
        let _ = writeln!(
            out,
            "\nMoved without changes: {} files, {}.",
            d.renames.len(),
            bytes(total)
        );
        for r in d.renames.iter().take(5) {
            let _ = writeln!(
                out,
                "  {:>10}  {} -> {}",
                bytes(r.size),
                display_path(&r.from),
                display_path(&r.to)
            );
        }
        if d.renames.len() > 5 {
            let _ = writeln!(out, "  ({} more)", d.renames.len() - 5);
        }
    }
    out
}

/// Repeated content inside one snapshot.
pub fn dupes_report(s: &Snapshot, top: usize) -> String {
    let t = s.totals();
    let mut out = String::new();
    let repeated = t.size - t.unique;
    let _ = writeln!(
        out,
        "{} files hold {} of content. Distinct chunks hold {}, so {} ({}) is repeated.",
        t.files,
        bytes(t.size),
        bytes(t.unique),
        bytes(repeated),
        percent(repeated, t.size),
    );

    let mut groups: HashMap<[u8; 32], Vec<usize>> = HashMap::new();
    for (i, e) in s.entries.iter().enumerate() {
        if let Kind::File { chunks } = &e.kind {
            if e.size == 0 {
                continue;
            }
            let mut h = blake3::Hasher::new();
            for &c in chunks {
                h.update(&s.chunks[c as usize].id);
            }
            groups.entry(*h.finalize().as_bytes()).or_default().push(i);
        }
    }
    let mut groups: Vec<Vec<usize>> = groups.into_values().filter(|g| g.len() > 1).collect();
    let wasted = |g: &Vec<usize>| s.entries[g[0]].size * (g.len() as u64 - 1);
    groups.sort_by(|x, y| wasted(y).cmp(&wasted(x)).then(x[0].cmp(&y[0])));
    let whole: u64 = groups.iter().map(wasted).sum();
    let _ = writeln!(
        out,
        "{} of that is whole files with an identical twin; the other {} is shared pieces of files that differ.",
        bytes(whole),
        bytes(repeated - whole.min(repeated)),
    );
    if t.hardlinks > 0 {
        let _ = writeln!(
            out,
            "{} hard links already share their bytes and are not counted.",
            t.hardlinks
        );
    }
    if !groups.is_empty() {
        let _ = writeln!(out, "\nIdentical files, by space a single copy would save:\n");
        for g in groups.iter().take(top) {
            let size = s.entries[g[0]].size;
            let _ = writeln!(out, "  {:>10}  {} copies of {}", bytes(wasted(g)), g.len(), bytes(size));
            for &i in g.iter().take(4) {
                let _ = writeln!(out, "      {}", s.entries[i].display());
            }
            if g.len() > 4 {
                let _ = writeln!(out, "      ({} more)", g.len() - 4);
            }
        }
        if groups.len() > top {
            let _ = writeln!(out, "  ({} more groups)", groups.len() - top);
        }
    }
    out
}

/// A summary of one snapshot.
pub fn show_report(s: &Snapshot) -> String {
    let t = s.totals();
    let mut out = String::new();
    let _ = writeln!(out, "root      {}", s.root);
    let _ = writeln!(
        out,
        "chunks    {} distinct, avg target {}",
        s.chunks.len(),
        bytes(u64::from(s.params.avg))
    );
    let _ = writeln!(
        out,
        "entries   {} files, {} directories, {} hard links, {} other",
        t.files, t.dirs, t.hardlinks, t.other
    );
    if t.unreadable > 0 {
        let _ = writeln!(out, "unread    {} paths could not be read", t.unreadable);
    }
    let _ = writeln!(
        out,
        "content   {} ({} bytes), {} in distinct chunks",
        bytes(t.size),
        t.size,
        bytes(t.unique)
    );
    let _ = writeln!(out, "on disk   {} ({} bytes)", bytes(t.alloc), t.alloc);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(bytes(0), "0 B");
        assert_eq!(bytes(1023), "1023 B");
        assert_eq!(bytes(1024), "1.00 KiB");
        assert_eq!(bytes(1536), "1.50 KiB");
        assert_eq!(bytes(10 * 1024 * 1024 - 1), "10.0 MiB");
        assert_eq!(bytes(1023 * 1024), "1023 KiB");
        assert_eq!(bytes(1024 * 1024 - 1), "1.00 MiB");
        assert_eq!(bytes(u64::MAX), "16.0 EiB");
        assert_eq!(signed(-1536), "-1.50 KiB");
        assert_eq!(signed(0), "0 B");
        assert_eq!(signed(5), "+5 B");
    }
}
