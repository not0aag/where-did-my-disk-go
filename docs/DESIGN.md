# Design

This is the long version of the README's "How it works": what each part does,
the rules it follows, and why.

## The question

"My disk is fuller than last month. What happened?" A `du` of each month
answers by path: `photos/` went from 40 GB to 52 GB. That misses two common
cases. A directory that was renamed shows up as 12 GB deleted and 12 GB
added, which is true by path and useless as an explanation. And a file that
grew by a few appended records or an inserted header looks the same as a file
that was rewritten.

Comparing content instead of paths handles both, but comparing whole-file
hashes only handles the first: change one byte and the hash of the whole
file changes. Comparing fixed-size blocks handles edits in place and fails on
insertions, because every block after the insertion point is shifted. That
leaves content-defined chunking.

## Pipeline

```text
walk (serial, sorted) -> chunk + hash (parallel) -> snapshot file
                                                        |
                         snapshot A, snapshot B -> diff -> text report, SVG
```

`scan` returns a `Snapshot`; `diff` takes two; nothing else is shared. Every
stage is a pure function of its input except the walk, which reads the
filesystem, and the snapshot's creation time.

## Chunking

FastCDC slides a 64-byte window over the data and cuts where a hash of the
window matches a bit pattern. The hash is a Gear hash:

```text
hash = (hash << 1) + GEAR[byte]
```

Each byte's table entry is shifted out of the 64-bit hash after 64 steps,
which is what makes the window 64 bytes wide without storing it. One shift,
one add and one table lookup per byte is why the cut-point search runs at
about 1.7 GiB/s on one core here.

Three details from the paper matter for the result:

1. No cut is allowed in the first `min` bytes of a chunk, so those bytes are
   not hashed at all. The hash starts from zero at `min`, which is safe
   because only the last 64 bytes affect it by the time a cut can happen.
2. Normalized chunking: until the chunk reaches the target size the mask has
   more one bits (a cut is less likely), after it fewer (more likely). At
   level 1 they have one bit more and one bit fewer than the plain mask for
   the target size. This narrows the spread of chunk sizes without moving cut
   points away from content.
3. The one bits of each mask are spread over the upper half of the word
   instead of packed at the bottom. Bit `k` of a Gear hash depends only on
   the last `k + 1` bytes, so low bits alone would make cuts depend on a few
   bytes; spreading them uses more of the window, which the paper reports
   improves deduplication.

A cut "at index i" ends the chunk before byte `i`; the byte that matched
belongs to the next chunk. This follows the paper's reference code and the
`fastcdc` crate, and keeping it means the two produce identical chunks, which
`same_cut_points_as_the_fastcdc_crate` checks on 6 MiB of random data at five
sizes from 256 B to 1 MiB and all four normalization levels.

The streaming reader keeps a buffer of at least `4 * max` bytes and refills
it whenever fewer than `max` unchunked bytes are left. A cut never looks
further than `max` bytes ahead, so the result is the same as chunking the
whole file in memory; `streaming_matches_in_memory` checks this with a
reader that returns short, irregular reads.

The measured mean chunk is about 1.2 times the target (79 KB for 64 KiB),
because the first `min = avg / 4` bytes are skipped before the search starts.

## Chunk identity

A chunk is named by the first 128 bits of its BLAKE3 hash. With `n` distinct
chunks the chance that any two collide is about `n^2 / 2^129`. A petabyte at
64 KiB is 2^34 chunks, which gives about 2^-61. A collision would make two
different chunks count as the same content in a report; nothing is stored or
deleted on the strength of it, so 128 bits is plenty and halves the chunk
table against the full 256. See ADR 0003.

## Snapshot format

The byte layout is in the doc comment of `src/snapshot.rs`. The choices:

- The chunk table holds each distinct chunk once; files are lists of indices
  into it. A 64 KiB chunk costs 17 or 19 bytes in the table and one to three
  bytes per reference.
- Entries are sorted by path and each path stores only what differs from the
  previous one. 14,175 Go source files take 570 KiB including their chunks.
- Paths are raw bytes, because Unix file names need not be UTF-8. They are
  converted for display only.
- The last 32 bytes are a BLAKE3 hash of everything before. `decode` checks
  it first, then checks every structural rule anyway: chunk indices in
  range, file sizes equal to the sum of their chunks, paths strictly sorted,
  hard links pointing at earlier regular files, counts no larger than the
  remaining bytes allow. The checksum catches accidents; the structural
  checks mean a hand-made file with a valid checksum still cannot make the
  program panic or allocate without bound.

Tests truncate an encoded snapshot at every length and flip every single bit
of it, and require an error each time.

## Disk accounting

Two sizes are kept for every entry:

- apparent size: the bytes in the file. Diffs are computed in these, because
  they are what chunks are made of.
- allocated size: `st_blocks * 512`. This is what `du` reports and what
  actually fills a disk. A sparse file with 64 MiB of holes has an apparent
  size of 64 MiB and an allocation of a few kilobytes.

Rules, chosen to agree with `du`:

- Directories count their own allocation (usually one 4 KiB block).
- A file with more than one link is counted once. The first of its paths in
  sorted order holds the bytes; the others are recorded as hard links with no
  allocation of their own.
- Symbolic links are recorded with their own size and not followed.
- With `-x`, directories on another device are recorded but not entered.

The agreement is tested on every Linux CI run, against `du -s -B1` on a tree
with a hard link, and was checked by hand on `/usr` here: 5,123,026,944 bytes
from both.

## Diff

For each file in B and each of its chunks, three set lookups decide its
class: is the chunk in the A file at the same path (kept), anywhere in A
(copied), or nowhere (new). The same is done for A against B (kept, moved
out, freed). Hard links resolve to their target for the same-path lookup, so
turning a copy into a hard link reads as a move, which is what happened.

Each class is summed per path and rolled up to every ancestor. Because the
classes partition each side's bytes,

```text
size in B = new + copied + kept
size in A = freed + moved out + kept before
```

and growth is the difference. Kept and kept before differ only when a file
contains the same chunk more than once.

A rename is reported when a file exists only in B, a file exists only in A,
and the two have identical chunk lists. Identical files are paired in path
order so the report is stable.

The text tree hides paths below 2% of the root's growth and churn, folds
chains of single-child directories into one line, and sums what it hides.
The SVG sizes cells by churn rather than by size, because churn adds up from
children to parents exactly and size would make the chart about the largest
unchanged files.

## Parallelism

The walk is one thread and sorted, so the order of entries, the chunk table
and the snapshot bytes are the same on every run over an unchanged tree
(`scanning_twice_gives_the_same_snapshot`). Reading and hashing files is a
rayon `par_iter` over the walk's output, collected in order, and the chunk
table is built afterwards in path order. On `/usr`, warm, that is 3 GiB/s on
4 cores; cold, the disk sets the pace at about 210 MiB/s.

## What I left out

- A modification-time cache. It would make repeat scans fast, at the cost of
  trusting timestamps, which tools like `rsync -t` and `touch` rewrite. I
  would add it behind a flag.
- Reflink awareness. Seeing shared extents needs `FIEMAP` on Linux and
  different calls elsewhere, and none of them are reachable from safe,
  portable Rust.
- Windows allocation sizes and file ids, for the same reason.
