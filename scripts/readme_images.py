"""Draws the pictures in the README from the CSV files the readme_data example writes.

    cargo run --release --example readme_data -- \\
        /usr/local/go1.24.7 /usr/local/go1.25.1 /usr/local/go1.25.1/bin/go data
    python scripts/readme_images.py data docs/img

Needs Pillow.
"""

import csv
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

BACKGROUND = (22, 23, 27)
PANEL = (32, 33, 38)
LINE = (58, 60, 67)
TEXT = (230, 230, 230)
MUTED = (154, 156, 163)
DIM = (92, 94, 101)
ORANGE = (230, 159, 0)
BLUE = (63, 155, 208)
GREEN = (0, 158, 115)
RED = (229, 96, 58)

# What each kind of byte is drawn as, everywhere.
KEPT, NEW, COPIED, FREED = BLUE, ORANGE, GREEN, (110, 112, 120)

FONTS = Path("/usr/share/fonts/opentype/inter")
MIB = 1 << 20
S = 2  # supersampling


def font(weight, size):
    for path in (FONTS / f"Inter-{weight}.otf", Path(f"Inter-{weight}.otf")):
        if path.exists():
            return ImageFont.truetype(str(path), round(size * S))
    return ImageFont.load_default(round(size * S))


def hexc(rgb):
    return "#%02x%02x%02x" % rgb


def canvas(w, h):
    img = Image.new("RGB", (w * S, h * S), BACKGROUND)
    return img, ImageDraw.Draw(img)


def save(img, w, h, path):
    img.resize((w, h), Image.Resampling.LANCZOS).save(path, optimize=True)


def mib(n):
    """Three significant figures, as whither prints sizes."""
    v = n / MIB
    if v < 1:
        k = n / 1024
        return f"{k:.0f} KiB" if k >= 100 else f"{k:.1f} KiB"
    return f"{v:.0f} MiB" if v >= 100 else f"{v:.1f} MiB" if v >= 10 else f"{v:.2f} MiB"


def read(path):
    with open(path, newline="") as f:
        return list(csv.DictReader(f))


def band(d, x0, y0a, y0b, x1, y1a, y1b, colour):
    """A ribbon from the span y0a..y0b at x0 to y1a..y1b at x1, eased like a Sankey link."""
    pts_top, pts_bottom = [], []
    steps = 48
    for k in range(steps + 1):
        u = k / steps
        e = u * u * (3 - 2 * u)
        x = x0 + (x1 - x0) * u
        pts_top.append((x * S, (y0a + (y1a - y0a) * e) * S))
        pts_bottom.append((x * S, (y0b + (y1b - y0b) * e) * S))
    d.polygon(pts_top + pts_bottom[::-1], fill=colour)


def blend(c, k):
    return tuple(round(BACKGROUND[i] + (c[i] - BACKGROUND[i]) * k) for i in range(3))


def flow(sizes, out):
    """Every byte of Go 1.24.7 on the left, every byte of Go 1.25.1 on the right."""
    r = next(row for row in sizes if row["avg"] == "65536")
    kept, moved, freed = int(r["kept_before"]), int(r["moved_out"]), int(r["freed"])
    kept_b, copied, new = int(r["kept"]), int(r["copied"]), int(r["new"])
    before, after = kept + moved + freed, kept_b + copied + new
    w, h = 1280, 520
    img, d = canvas(w, h)
    top, height = 70, 380
    scale = height / max(before, after)
    xl, xr, bw = 250, 980, 46
    gap = 6

    def stack(x, parts):
        y, spans = top, []
        for size, colour in parts:
            hh = size * scale
            d.rectangle((x * S, y * S, (x + bw) * S, (y + hh) * S), fill=colour)
            spans.append((y, y + hh))
            y += hh + gap
        return spans

    left = stack(xl, [(kept, KEPT), (moved, COPIED), (freed, FREED)])
    right = stack(xr, [(kept_b, KEPT), (copied, COPIED), (new, NEW)])
    band(d, xl + bw, *left[0], xr, *right[0], blend(KEPT, 0.35))
    band(d, xl + bw, *left[1], xr, *right[1], blend(COPIED, 0.45))
    # Freed bytes fade out, new ones fade in.
    for k in range(40):
        a = 1 - k / 40
        x = xl + bw + k * 6
        d.rectangle((x * S, left[2][0] * S, (x + 6) * S, left[2][1] * S), fill=blend(FREED, 0.5 * a))
        x = xr - (k + 1) * 6
        d.rectangle((x * S, right[2][0] * S, (x + 6) * S, right[2][1] * S), fill=blend(NEW, 0.45 * a))

    d.text(((xl + bw / 2) * S, 30 * S), "Go 1.24.7", font=font("Bold", 20), fill=TEXT, anchor="mm")
    d.text(((xr + bw / 2) * S, 30 * S), "Go 1.25.1", font=font("Bold", 20), fill=TEXT, anchor="mm")
    d.text(((xl + bw / 2) * S, 52 * S), mib(before), font=font("Regular", 15), fill=MUTED, anchor="mm")
    d.text(((xr + bw / 2) * S, 52 * S), mib(after), font=font("Regular", 15), fill=MUTED, anchor="mm")

    def label(x, span, title, size, colour, anchor):
        mid = (span[0] + span[1]) / 2
        mid = max(mid, span[0] + 10)
        d.text((x * S, (mid - 10) * S), title, font=font("Medium", 17), fill=colour, anchor=anchor)
        d.text((x * S, (mid + 12) * S), mib(size), font=font("Regular", 15), fill=MUTED, anchor=anchor)

    label(xl - 16, left[0], "kept", kept, KEPT, "rm")
    label(xl - 16, (left[1][0], left[1][0]), "moved elsewhere", moved, COPIED, "rm")
    label(xl - 16, left[2], "freed", freed, TEXT, "rm")
    label(xr + bw + 16, right[0], "kept", kept_b, KEPT, "lm")
    label(xr + bw + 16, (right[1][0] + 4, right[1][0] + 4), "copied from elsewhere", copied, COPIED, "lm")
    label(xr + bw + 16, right[2], "new", new, NEW, "lm")
    d.text((w / 2 * S, (h - 30) * S), "Same path, same bytes: kept.  Same bytes, other path: moved or copied.  Bytes nowhere in the other tree: freed or new.",
           font=font("Regular", 15), fill=MUTED, anchor="mm")
    save(img, w, h, out / "flow.png")


def tools(dirs, out):
    """The prebuilt tools in pkg/tool/linux_amd64: which Go 1.25 dropped."""
    rows = [r for r in dirs if r["path"].startswith("pkg/tool/linux_amd64/") and r["depth"] == "4"]
    rows.sort(key=lambda r: -(int(r["freed"]) + int(r["moved_out"]) + int(r["kept_before"])))
    w = 1280
    row_h, top = 30, 74
    h = top + row_h * len(rows) + 40
    img, d = canvas(w, h)
    biggest = max(int(r["freed"]) + int(r["moved_out"]) + int(r["kept_before"]) for r in rows)
    x0, x1 = 210, 900
    gone = sum(1 for r in rows if int(r["new"]) + int(r["kept"]) + int(r["copied"]) == 0)
    d.text((24 * S, 24 * S), f"pkg/tool/linux_amd64: {len(rows)} prebuilt tools in Go 1.24.7, {len(rows) - gone} in Go 1.25.1",
           font=font("Medium", 18), fill=TEXT, anchor="lt")
    for i, r in enumerate(rows):
        y = top + i * row_h
        size_before = int(r["freed"]) + int(r["moved_out"]) + int(r["kept_before"])
        size_after = int(r["new"]) + int(r["kept"]) + int(r["copied"])
        dropped = size_after == 0
        name = r["path"].rsplit("/", 1)[1]
        d.text(((x0 - 14) * S, (y + 11) * S), name, font=font("Medium", 15), fill=MUTED if dropped else TEXT, anchor="rm")
        length = (x1 - x0) * size_before / biggest
        colour = FREED if dropped else NEW
        d.rounded_rectangle((x0 * S, (y + 2) * S, (x0 + length) * S, (y + 20) * S), radius=3 * S, fill=colour)
        note = "not shipped in 1.25, built by go tool when needed" if dropped else f"rebuilt: {mib(size_after)}, every chunk new"
        d.text(((x0 + length + 12) * S, (y + 11) * S), f"{mib(size_before)}   {note}", font=font("Regular", 14),
               fill=MUTED, anchor="lm")
    save(img, w, h, out / "tools.png")


def changes(dirs, out):
    """Where bytes were freed and added, for the paths with the most churn."""
    keep = ["pkg/tool/linux_amd64", "bin/go", "src/cmd/compile", "src/cmd/vendor", "src/runtime", "src/crypto",
            "bin/gofmt", "src/cmd/go", "src/internal/trace", "src/encoding/json", "src/time/tzdata", "src/net/http"]
    by_path = {r["path"]: r for r in dirs}
    rows = [by_path[p] for p in keep if p in by_path]
    w, row_h, top = 1280, 34, 84
    h = top + row_h * len(rows) + 46
    img, d = canvas(w, h)
    mid = 700
    biggest = max(max(int(r["freed"]) + int(r["moved_out"]), int(r["new"]) + int(r["copied"])) for r in rows)
    half = 400
    d.text(((mid - 12) * S, 40 * S), "freed or moved out", font=font("Medium", 16), fill=MUTED, anchor="rm")
    d.text(((mid + 12) * S, 40 * S), "new or copied in", font=font("Medium", 16), fill=NEW, anchor="lm")
    for i, r in enumerate(rows):
        y = top + i * row_h
        out_b = int(r["freed"]) + int(r["moved_out"])
        in_b = int(r["new"]) + int(r["copied"])
        net = in_b + int(r["kept"]) - (out_b + int(r["kept_before"]))
        lo = half * out_b / biggest
        hi = half * in_b / biggest
        d.rectangle(((mid - lo) * S, (y + 4) * S, mid * S, (y + 24) * S), fill=FREED)
        d.rectangle((mid * S, (y + 4) * S, (mid + hi) * S, (y + 24) * S), fill=NEW)
        d.text(((mid - lo - 10) * S, (y + 14) * S), r["path"], font=font("Medium", 14), fill=TEXT, anchor="rm")
        sign = "+" if net >= 0 else "-"
        d.text(((mid + hi + 10) * S, (y + 14) * S), f"{sign}{mib(abs(net))} net", font=font("Regular", 13),
               fill=MUTED, anchor="lm")
    d.line((mid * S, (top - 6) * S, mid * S, (top + row_h * len(rows)) * S), fill=LINE, width=S)
    d.text((24 * S, (h - 22) * S), "Twelve paths with the most change between Go 1.24.7 and 1.25.1, at 64 KiB chunks.",
           font=font("Regular", 14), fill=MUTED, anchor="lm")
    save(img, w, h, out / "changes.png")


def chunks(rows, out):
    """The first 4 MiB of a file cut two ways, before and after inserting one byte 1 MiB in."""
    w = 1280
    left, right, top = 200, 40, 60
    window = 4 * MIB
    lanes = [("fixed", "original", "64 KiB blocks"), ("fixed", "edited", "after the insert"),
             ("fastcdc", "original", "FastCDC chunks"), ("fastcdc", "edited", "after the insert")]
    h = top + 4 * 52 + 48 + 70
    img, d = canvas(w, h)

    def x(b):
        return left + (w - left - right) * b / window

    y = top
    for k, (method, version, name) in enumerate(lanes):
        if k == 2:
            y += 48
        pieces = [r for r in rows if r["method"] == method and r["version"] == version]
        for p in pieces:
            s, l = int(p["start"]), int(p["len"])
            e = min(s + l, window)
            found = p["in_original"] == "true"
            colour = KEPT if version == "original" else (KEPT if found else NEW)
            d.rectangle((x(s) * S + S, y * S, x(e) * S - S, (y + 36) * S), fill=colour)
        d.text(((left - 14) * S, (y + 18) * S), name, font=font("Medium" if version == "original" else "Regular", 15),
               fill=TEXT if version == "original" else MUTED, anchor="rm")
        if version == "edited":
            changed = sum(1 for p in pieces if p["in_original"] == "false")
            d.text((x(window) * S, (y + 46) * S), f"{changed} of {len(pieces)} pieces no longer match the original",
                   font=font("Medium", 14), fill=NEW if changed > 1 else KEPT, anchor="rt")
        y += 52
    d.line((x(1 * MIB) * S, (top - 18) * S, x(1 * MIB) * S, (y - 10) * S), fill=RED, width=2 * S)
    d.text((x(1 * MIB) * S, (top - 22) * S), "one byte inserted here", font=font("Medium", 14), fill=RED, anchor="mb")
    for m in range(5):
        d.text((x(m * MIB) * S, (y + 20) * S), f"{m} MiB", font=font("Regular", 13), fill=MUTED, anchor="mt")
    save(img, w, h, out / "chunks.png")


def chunk_size(sizes, out):
    """Smaller chunks find more shared bytes and cost a bigger snapshot: two panels, one each."""
    rows = sorted(sizes, key=lambda r: int(r["avg"]))
    names = {4096: "4K", 16384: "16K", 65536: "64K", 1048576: "1M"}
    w, h = 1280, 330
    img, d = canvas(w, h)
    panels = [("Kept or copied: found in the old tree", lambda r: (int(r["kept"]) + int(r["copied"])) / MIB, "MiB", KEPT),
              ("Snapshot of Go 1.24.7", lambda r: int(r["snapshot_bytes"]) / 1024, "KiB", ORANGE)]
    pw = 520
    for k, (title, value, unit, colour) in enumerate(panels):
        px = 60 + k * (pw + 100)
        d.text((px * S, 30 * S), title, font=font("Medium", 17), fill=TEXT, anchor="lt")
        vals = [value(r) for r in rows]
        peak = max(vals) * 1.15
        base, top = 270, 80
        bw = 90
        for i, (r, v) in enumerate(zip(rows, vals)):
            bx = px + 30 + i * (bw + 40)
            bh = (base - top) * v / peak
            d.rounded_rectangle((bx * S, (base - bh) * S, (bx + bw) * S, base * S), radius=4 * S, fill=colour)
            d.rectangle((bx * S, (base - 4) * S, (bx + bw) * S, base * S), fill=colour)
            label = f"{v:,.0f} {unit}" if v >= 10 else f"{v:.2f} {unit}"
            d.text(((bx + bw / 2) * S, (base - bh - 10) * S), label, font=font("Medium", 15), fill=TEXT, anchor="mb")
            d.text(((bx + bw / 2) * S, (base + 12) * S), names[int(r["avg"])], font=font("Regular", 15), fill=MUTED, anchor="mt")
        d.line((px * S, base * S, (px + pw) * S, base * S), fill=LINE, width=S)
    d.text((w / 2 * S, (h - 14) * S), "--avg, the target chunk size. 64K is the default.", font=font("Regular", 14), fill=MUTED, anchor="mb")
    save(img, w, h, out / "chunk-size.png")


def banner(sizes, out):
    r = next(row for row in sizes if row["avg"] == "65536")
    w, h = 1280, 360
    img, d = canvas(w, h)
    d.text((48 * S, 96 * S), "where did my disk go", font=font("Bold", 60), fill=TEXT)
    d.rectangle((50 * S, 180 * S, 130 * S, 183 * S), fill=ORANGE)
    for i, line in enumerate(["du tells you how big things are.", "This tells you what changed."]):
        d.text((50 * S, (196 + 34 * i) * S), line, font=font("Regular", 25), fill=MUTED)
    # Two bars: the old tree and the new one, split by where each byte went.
    parts_a = [(int(r["kept_before"]), KEPT), (int(r["moved_out"]), COPIED), (int(r["freed"]), FREED)]
    parts_b = [(int(r["kept"]), KEPT), (int(r["copied"]), COPIED), (int(r["new"]), NEW)]
    total = max(sum(p[0] for p in parts_a), sum(p[0] for p in parts_b))
    x0, width = 790, 440
    for k, (parts, name) in enumerate([(parts_a, "Go 1.24.7"), (parts_b, "Go 1.25.1")]):
        y = 110 + k * 90
        d.text((x0 * S, (y - 12) * S), name, font=font("Medium", 15), fill=MUTED, anchor="lb")
        x = x0
        for size, colour in parts:
            ww = width * size / total
            d.rectangle((x * S, y * S, (x + ww) * S, (y + 40) * S), fill=colour)
            x += ww
    d.text((x0 * S, 300 * S), "kept", font=font("Regular", 14), fill=KEPT, anchor="lm")
    d.text(((x0 + 60) * S, 300 * S), "moved", font=font("Regular", 14), fill=COPIED, anchor="lm")
    d.text(((x0 + 130) * S, 300 * S), "freed", font=font("Regular", 14), fill=MUTED, anchor="lm")
    d.text(((x0 + 190) * S, 300 * S), "new", font=font("Regular", 14), fill=NEW, anchor="lm")
    save(img, w, h, out / "banner.png")


def numbers(out):
    """Each figure is from a command shown in the README's Measurements section."""
    cells = [
        ("3.0 GiB/s", "scanning a warm /usr", "4.54 GiB, 81,761 files, 4 cores"),
        ("0 bytes", "off from du -sB1", "5,123,026,944 bytes on /usr"),
        ("99.96%", "of a file still matched", "after a 1-byte insert; fixed blocks: 51%"),
        ("570 KiB", "snapshot of a 241 MiB tree", "Go 1.24.7, 14,175 files"),
    ]
    w, h, cw = 1280, 150, 320
    parts = [
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}">',
        f'<rect width="{w}" height="{h}" rx="10" fill="{hexc(BACKGROUND)}"/>',
        '<g font-family="Inter, Segoe UI, Helvetica, Arial, sans-serif" text-anchor="middle">',
    ]
    for i, (big, line1, line2) in enumerate(cells):
        x = cw * i + cw // 2
        if i:
            parts.append(f'<line x1="{cw * i}" y1="30" x2="{cw * i}" y2="{h - 30}" stroke="#34363d"/>')
        parts.append(f'<text x="{x}" y="66" font-size="40" font-weight="700" fill="{hexc(ORANGE)}">{big}</text>')
        parts.append(f'<text x="{x}" y="98" font-size="17" fill="{hexc(TEXT)}">{line1}</text>')
        parts.append(f'<text x="{x}" y="122" font-size="15" fill="{hexc(MUTED)}">{line2}</text>')
    parts.append("</g></svg>\n")
    (out / "numbers.svg").write_text("\n".join(parts))


def pipeline(out):
    boxes = [
        ("Walk", ["the tree in sorted", "order; hard links", "counted once"]),
        ("Chunk", ["every file cut by", "FastCDC, on all", "cores at once"]),
        ("Name", ["each chunk by the", "first 16 bytes of", "its BLAKE3 hash"]),
        ("Snapshot", ["chunk table once,", "files as lists of", "indices, checksummed"]),
        ("Diff", ["set lookups over", "chunk ids, rolled", "up the tree"]),
        ("Report", ["a tree of where the", "space went, plus an", "SVG icicle chart"]),
    ]
    w, h, bw, gap = 1280, 250, 180, 36
    x0 = (w - (6 * bw + 5 * gap)) // 2
    parts = [
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}">',
        '<defs><marker id="head" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto">'
        f'<path d="M0,0 L10,5 L0,10 z" fill="{hexc(MUTED)}"/></marker></defs>',
        f'<rect width="{w}" height="{h}" rx="10" fill="#202126"/>',
        f'<g font-family="Inter, Segoe UI, Helvetica, Arial, sans-serif" fill="{hexc(TEXT)}" text-anchor="middle">',
        f'<text x="{x0 + (3 * bw + 2 * gap) // 2}" y="36" font-size="15" fill="{hexc(MUTED)}">whither snap</text>',
        f'<text x="{x0 + 4 * (bw + gap) + (2 * bw + gap) // 2}" y="36" font-size="15" fill="{hexc(MUTED)}">whither diff</text>',
        f'<line x1="{x0}" y1="46" x2="{x0 + 4 * bw + 3 * gap}" y2="46" stroke="#3a3c43"/>',
        f'<line x1="{x0 + 4 * (bw + gap)}" y1="46" x2="{x0 + 6 * bw + 5 * gap}" y2="46" stroke="#3a3c43"/>',
    ]
    for i, (title, lines) in enumerate(boxes):
        bx = x0 + i * (bw + gap)
        stroke = hexc(ORANGE) if title in ("Chunk", "Diff") else "#3a3c43"
        parts.append(f'<rect x="{bx}" y="66" width="{bw}" height="150" rx="8" fill="#2a2b31" stroke="{stroke}"/>')
        parts.append(f'<text x="{bx + bw // 2}" y="100" font-size="17" font-weight="600">{title}</text>')
        for k, line in enumerate(lines):
            parts.append(f'<text x="{bx + bw // 2}" y="{134 + 20 * k}" font-size="13" fill="{hexc(MUTED)}">{line}</text>')
        if i:
            parts.append(f'<line x1="{bx - gap + 4}" y1="141" x2="{bx - 4}" y2="141" stroke="{hexc(MUTED)}" stroke-width="1.5" marker-end="url(#head)"/>')
    parts.append("</g></svg>\n")
    (out / "pipeline.svg").write_text("\n".join(parts))


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    data, out = Path(sys.argv[1]), Path(sys.argv[2])
    out.mkdir(parents=True, exist_ok=True)
    sizes = read(data / "sizes.csv")
    dirs = read(data / "dirs.csv")
    banner(sizes, out)
    numbers(out)
    pipeline(out)
    flow(sizes, out)
    tools(dirs, out)
    changes(dirs, out)
    chunks(read(data / "chunks.csv"), out)
    chunk_size(sizes, out)


if __name__ == "__main__":
    main()
