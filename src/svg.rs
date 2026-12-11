//! An icicle chart of a diff, as a standalone SVG.
//!
//! Each row is one level of the directory tree. A path's width is its churn
//! (bytes new, copied, moved out or freed), which adds up exactly from
//! children to parents, so the chart shows where things happened rather than
//! where the big unchanged files are. Each cell is split into the four kinds
//! of change, in the same colours throughout.

use std::fmt::Write;

use crate::diff::Diff;
use crate::report::{bytes, signed};

const WIDTH: f64 = 1200.0;
const ROW: f64 = 30.0;
const TOP: f64 = 64.0;
const CHAR: f64 = 6.6;

/// The four kinds of change, in drawing order, with their colours.
const KINDS: [(&str, &str); 4] = [
    ("new", "#d95f02"),
    ("copied", "#1b9e77"),
    ("moved out", "#7570b3"),
    ("freed", "#a6a6a6"),
];

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn fit(label: &str, width: f64) -> Option<String> {
    let room = ((width - 8.0) / CHAR).floor() as usize;
    let n = label.chars().count();
    if room >= n {
        Some(label.to_string())
    } else if room >= 6 {
        Some(format!("{}…", label.chars().take(room - 1).collect::<String>()))
    } else {
        None
    }
}

/// Draw `d` down to `depth` levels below the root.
pub fn icicle(d: &Diff, title: &str, depth: usize) -> String {
    let root = &d.nodes[0];
    let total = root.flow.churn().max(1) as f64;
    let height = TOP + ROW * (depth as f64 + 1.0) + 40.0;
    let mut out = String::new();
    let _ = writeln!(
        out,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{height}" viewBox="0 0 {WIDTH} {height}" font-family="ui-monospace, SFMono-Regular, Menlo, Consolas, monospace" font-size="11">"#
    );
    let _ = writeln!(out, r##"<rect width="100%" height="100%" fill="#ffffff"/>"##);
    let f = &root.flow;
    let _ = writeln!(
        out,
        r##"<text x="8" y="22" font-size="14" fill="#222">{} {}: {} of content, {} on disk</text>"##,
        escape(title),
        signed(f.growth()),
        format_args!("{} to {}", bytes(f.before()), bytes(f.after())),
        signed(f.alloc_growth()),
    );
    let mut x = 8.0;
    for (i, (name, colour)) in KINDS.iter().enumerate() {
        let v = [f.new, f.copied, f.left, f.freed][i];
        let label = format!("{name} {}", bytes(v));
        let _ = writeln!(out, r#"<rect x="{x}" y="34" width="12" height="12" fill="{colour}"/>"#);
        let _ = writeln!(
            out,
            r##"<text x="{}" y="44" fill="#333">{}</text>"##,
            x + 16.0,
            escape(&label)
        );
        x += 16.0 + CHAR * label.len() as f64 + 18.0;
    }

    let mut stack = vec![(0usize, 0usize, 0.0f64)];
    while let Some((i, level, x0)) = stack.pop() {
        let n = &d.nodes[i];
        let churn = n.flow.churn() as f64;
        let w = churn / total * WIDTH;
        if w < 1.0 {
            continue;
        }
        let y = TOP + ROW * level as f64;
        let parts = [n.flow.new, n.flow.copied, n.flow.left, n.flow.freed];
        let mut px = x0;
        for (v, (_, colour)) in parts.iter().zip(KINDS) {
            let pw = *v as f64 / churn * w;
            if pw > 0.0 {
                let _ = writeln!(
                    out,
                    r#"<rect x="{px:.2}" y="{y}" width="{pw:.2}" height="{}" fill="{colour}" fill-opacity="0.85"/>"#,
                    ROW - 2.0
                );
            }
            px += pw;
        }
        let name = if i == 0 {
            ".".to_string()
        } else {
            n.name() + if n.is_dir { "/" } else { "" }
        };
        let _ = writeln!(
            out,
            r##"<rect x="{x0:.2}" y="{y}" width="{w:.2}" height="{}" fill="none" stroke="#ffffff"><title>{} {}</title></rect>"##,
            ROW - 2.0,
            escape(&crate::snapshot::display_path(&n.path)),
            signed(n.flow.growth()),
        );
        if let Some(text) = fit(&name, w) {
            let _ = writeln!(
                out,
                r##"<text x="{:.2}" y="{}" fill="#111">{}</text>"##,
                x0 + 4.0,
                y + 12.0,
                escape(&text)
            );
            if let Some(growth) = fit(&signed(n.flow.growth()), w) {
                let _ = writeln!(
                    out,
                    r##"<text x="{:.2}" y="{}" fill="#222" font-size="10">{growth}</text>"##,
                    x0 + 4.0,
                    y + 24.0
                );
            }
        }
        if level < depth {
            let mut cx = x0;
            for &c in &n.children {
                stack.push((c, level + 1, cx));
                cx += d.nodes[c].flow.churn() as f64 / total * WIDTH;
            }
        }
    }
    let _ = writeln!(
        out,
        r##"<text x="8" y="{}" fill="#555">Width is bytes changed, split by kind of change. Hover a cell for its full path.</text>"##,
        height - 14.0
    );
    out.push_str("</svg>\n");
    out
}
