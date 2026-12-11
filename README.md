<p align="center">
  <img src="docs/img/banner.png" alt="where did my disk go: du tells you how big things are, this tells you what changed. On the right, two bars for Go 1.24.7 and Go 1.25.1, split into bytes kept, moved, freed and new." width="100%">
</p>

<p align="center">
  <a href="https://github.com/not0aag/where-did-my-disk-go/actions/workflows/ci.yml"><img src="https://github.com/not0aag/where-did-my-disk-go/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://www.rust-lang.org"><img src="https://img.shields.io/badge/rust-1.85%2B-orange" alt="Rust 1.85 or newer"></a>
  <a href="Cargo.toml"><img src="https://img.shields.io/badge/unsafe-forbidden-success" alt="No unsafe code"></a>
  <a href="#license"><img src="https://img.shields.io/badge/license-MIT%20or%20Apache--2.0-blue" alt="MIT or Apache 2.0"></a>
</p>

<p align="center">
  <img src="docs/img/numbers.svg" alt="3.0 GiB/s scanning a warm /usr of 4.54 GiB and 81,761 files on 4 cores; 0 bytes off from du -sB1 on /usr; 99.96% of a file still matched after a one-byte insert, against 51% for fixed blocks; a 570 KiB snapshot of a 241 MiB tree" width="100%">
</p>

Your disk filled up between Monday and Friday. `du` can tell you how big every folder is today, but not what changed: which bytes are new, which were deleted, and which only moved. `whither` takes a snapshot of a directory tree, and later compares two snapshots and tells you where the space went.

It cuts every file into content-defined chunks, so it recognises the same bytes wherever they turn up. A file that moved is a move, not a delete and an add. A file with a line inserted near the top is mostly the same file, not a new one.

## Go 1.24 to Go 1.25

Two Go toolchains side by side. Go 1.25.1 is 45 MiB smaller than 1.24.7, and the diff explains why without anyone reading release notes. Every byte of the old tree on the left, every byte of the new one on the right:

<p align="center">
  <img src="docs/img/flow.png" alt="Go 1.24.7, 241 MiB, on the left: 88.6 MiB kept, 3.51 MiB moved elsewhere, 149 MiB freed. Go 1.25.1, 196 MiB, on the right: 88.6 MiB kept, 1.10 MiB copied from elsewhere, 106 MiB new." width="100%">
</p>

Most of the drop is in one folder. Go 1.24 shipped 18 prebuilt tools and 1.25 ships 7. The Go 1.25 release notes say the distribution "will include fewer prebuilt tool binaries" and that `go tool` builds the rest when they are needed:

<p align="center">
  <img src="docs/img/tools.png" alt="The 18 tools in pkg/tool/linux_amd64 of Go 1.24.7 by size. compile, vet, link, cover, asm, cgo and preprofile are rebuilt in 1.25 with every chunk new. pprof, trace, objdump, doc, covdata, fix, addr2line, nm, buildid, test2json and pack are no longer shipped." width="100%">
</p>

The rest of the change is spread thin. Each row here is a path, with what it lost on the left and what it gained on the right:

<p align="center">
  <img src="docs/img/changes.png" alt="Diverging bars for twelve paths. pkg/tool/linux_amd64 lost far more than it gained, -49.6 MiB net. bin/go, src/cmd/compile, src/runtime and the others churned in both directions with small net changes." width="100%">
</p>

And one thing that only looks like a change: 25 trace test files moved from `oldtrace/` to `tracev1/` without a byte changing. `whither` reports them as a 1.09 MiB move, not 1.09 MiB deleted and 1.09 MiB added.

This is the command, and the start of what it prints:

```console
$ whither snap /usr/local/go1.24.7 -o go1.24.7.snap
scanned /usr/local/go1.24.7: 14175 files, 241 MiB in 0.14 s (1.71 GiB/s)
wrote go1.24.7.snap (570 KiB)
$ whither snap /usr/local/go1.25.1 -o go1.25.1.snap
$ whither diff go1.24.7.snap go1.25.1.snap --depth 3 --svg go.svg
go1.25.1.snap shrank by 45.0 MiB since go1.24.7.snap: 241 MiB to 196 MiB of file content, -44.1 MiB on disk.

  new          106 MiB  content that was nowhere in the old tree
  copied      1.10 MiB  content the old tree had at another path
  kept        88.6 MiB  content unchanged at the same path
  moved out   3.51 MiB  old content that is now at another path
  freed        149 MiB  old content that is gone
```

<details>
<summary>The rest of the output: the tree of changes and the moved files</summary>

```console
Where it changed:

  .                          -45.0 MiB
  ├── pkg/                   -49.6 MiB  new 50.1 MiB, freed 97.3 MiB, moved out 2.41 MiB
  │   ├── tool/linux_amd64/  -49.6 MiB  new 50.1 MiB, freed 97.3 MiB, moved out 2.41 MiB
  │   │   ├── pprof          -13.3 MiB  freed 13.3 MiB, deleted
  │   │   ├── trace          -12.8 MiB  freed 10.4 MiB, moved out 2.41 MiB, deleted
  │   │   ├── objdump        -4.40 MiB  freed 4.40 MiB, deleted
  │   │   ├── doc            -3.29 MiB  freed 3.29 MiB, deleted
  │   │   ├── covdata        -2.86 MiB  freed 2.86 MiB, deleted
  │   │   ├── fix            -2.82 MiB  freed 2.82 MiB, deleted
  │   │   ├── addr2line      -2.50 MiB  freed 2.50 MiB, deleted
  │   │   ├── nm             -2.48 MiB  freed 2.48 MiB, deleted
  │   │   └── (10 more)      -5.10 MiB
  │   └── (1 more)              +125 B
  ├── src/                   +4.07 MiB  new 38.2 MiB, copied 1.10 MiB, freed 34.1 MiB, moved out 1.09 MiB
  │   ├── encoding/          +1.46 MiB  new 2.02 MiB, freed 572 KiB
  │   │   ├── json/          +1.45 MiB  new 1.83 MiB, freed 387 KiB
  │   │   └── (5 more)       +3.53 KiB
  │   ├── cmd/                +947 KiB  new 18.4 MiB, copied 8.34 KiB, freed 17.4 MiB, moved out 5.65 KiB
  │   │   ├── vendor/         +288 KiB  new 3.41 MiB, freed 3.13 MiB
  │   │   ├── compile/        +258 KiB  new 9.52 MiB, copied 2.69 KiB, freed 9.27 MiB
  │   │   └── (18 more)       +402 KiB
  │   ├── runtime/            +858 KiB  new 4.10 MiB, freed 3.26 MiB, moved out 4.21 KiB
  │   ├── crypto/             +163 KiB  new 2.98 MiB, freed 2.82 MiB
  │   └── (48 more)           +704 KiB
  ├── bin/                    +675 KiB  new 17.0 MiB, freed 16.4 MiB
  │   ├── go                  +602 KiB  new 14.2 MiB, freed 13.6 MiB
  │   └── gofmt              +73.0 KiB  new 2.86 MiB, freed 2.79 MiB
  └── (7 more)                -150 KiB

Moved without changes: 25 files, 1.09 MiB.
     361 KiB  src/internal/trace/internal/oldtrace/testdata/stress_1_11_good -> src/internal/trace/internal/tracev1/testdata/stress_1_11_good
     345 KiB  src/internal/trace/internal/oldtrace/testdata/stress_1_21_good -> src/internal/trace/internal/tracev1/testdata/stress_1_21_good
     315 KiB  src/internal/trace/internal/oldtrace/testdata/stress_1_19_good -> src/internal/trace/internal/tracev1/testdata/stress_1_19_good
    27.5 KiB  src/internal/trace/internal/oldtrace/testdata/http_1_19_good -> src/internal/trace/internal/tracev1/testdata/http_1_19_good
    25.2 KiB  src/internal/trace/internal/oldtrace/testdata/fmt_1_21_pprof_good -> src/internal/trace/internal/tracev1/testdata/fmt_1_21_pprof_good
  (20 more)
```

</details>

`--svg` draws the same diff as an icicle chart you can hover over. Width is bytes changed, so it shows where things happened rather than where the big unchanged files are:

![Icicle chart of the change from Go 1.24.7 to Go 1.25.1](docs/go-1.24-to-1.25.svg)

## Why chunks, and why these chunks

The simple way to spot shared content is to cut every file into fixed 64 KiB blocks and compare their hashes. That breaks the moment a single byte is inserted: every block after it shifts, and none of them match any more. Content-defined chunking puts the cuts where the bytes themselves say to (FastCDC uses a rolling hash over a small window), so after an edit the cuts fall back into the same places within a few kilobytes.

Here is the first 4 MiB of the `go` binary, cut both ways, before and after inserting one byte 1 MiB in. Blue pieces of the edited file are found in the original, orange ones are not:

<p align="center">
  <img src="docs/img/chunks.png" alt="Four rows of chunks. Fixed 64 KiB blocks: after the insert, 48 of 64 pieces no longer match. FastCDC chunks: after the insert, 1 of 53 pieces no longer matches." width="100%">
</p>

The same test on a whole file, the 199 MB `libLLVM.so` from Rust 1.97 (`cargo run --release --example shift -- FILE`), measures how much of the edited file is found in pieces of the original:

| edit                            | fixed blocks | FastCDC |
|---------------------------------|-------------:|--------:|
| insert 1 byte at the start      |        1.84% |  99.96% |
| insert 1 byte in the middle     |       51.38% |  99.96% |
| delete 100 bytes in the middle  |       51.32% |  99.96% |
| overwrite 1 byte in the middle  |       99.97% |  99.96% |

The 1.84% fixed blocks keep after an insertion at the start is blocks of padding that repeat anyway. FastCDC loses one chunk wherever the edit lands, and gives up a little on the in-place overwrite because its chunks average a bit more than 64 KiB.

Chunk size is a trade. Smaller chunks find more shared content and make bigger snapshots:

<p align="center">
  <img src="docs/img/chunk-size.png" alt="Two bar charts over chunk sizes 4K, 16K, 64K and 1M. Bytes found in the old Go tree: 108, 97, 90 and 87 MiB. Snapshot of Go 1.24.7: 1,383, 730, 570 and 527 KiB." width="100%">
</p>

The default is 64K. [ADR 0001](docs/adr/0001-default-chunk-size.md) has the reasoning.

## How it works

<p align="center">
  <img src="docs/img/pipeline.svg" alt="whither snap: walk, chunk, name, snapshot. whither diff: diff, report." width="100%">
</p>

A scan walks the tree in sorted order, then reads and chunks files on all cores. Each chunk is named by the first 16 bytes of its BLAKE3 hash. Hard links are counted once, by device and inode, with the first path in sorted order owning the bytes, which is what `du` does. The snapshot stores the chunk table once and each file as a list of indices into it, with paths prefix-compressed and a BLAKE3 checksum over the whole file. A diff is then set lookups over chunk ids, rolled up the directory tree.

The chunker is a from-scratch FastCDC (Xia et al., USENIX ATC 2016). A test checks that its cut points are identical to those of the `fastcdc` crate at five chunk sizes and all four normalization levels. [docs/DESIGN.md](docs/DESIGN.md) covers the format and the accounting rules, and the decisions are in [docs/adr](docs/adr).

Every byte of the newer snapshot is new (no file in the old snapshot had its chunk), copied (the old snapshot had it at another path) or kept (the same path already had it). Every byte of the old snapshot is likewise kept, moved out or freed. Sizes are file contents, what `ls -l` shows. The "on disk" figure is allocated space, which is what `du` counts and what fills a disk.

## Try it

```console
$ cargo install --git https://github.com/not0aag/where-did-my-disk-go
$ whither snap DIR -o FILE [--avg 64K] [-x]
$ whither diff OLD NEW [--svg FILE] [--depth N] [--min-share PERCENT]
$ whither dupes SNAPSHOT_OR_DIR [--top N]
$ whither show SNAPSHOT
```

Either side of `diff` can be a directory, which is scanned on the spot. `-x` stays on one filesystem, like `du -x`. Symbolic links are recorded and not followed, and a path that cannot be read is a warning, not an error.

`dupes` finds repeated content in one tree, both whole files with an identical twin and pieces shared by files that differ:

```console
$ whither dupes /usr --top 3
scanned /usr: 81761 files, 4.54 GiB in 1.47 s (3.10 GiB/s)
81761 files hold 4.54 GiB of content. Distinct chunks hold 4.33 GiB, so 211 MiB (5%) is repeated.
119 MiB of that is whole files with an identical twin; the other 91.5 MiB is shared pieces of files that differ.
6 hard links already share their bytes and are not counted.

Identical files, by space a single copy would save:

    4.15 MiB  3 copies of 2.07 MiB
      share/doc/libboost-iostreams1.83.0/copyright
      share/doc/libboost-locale1.83.0/copyright
      share/doc/libboost-thread1.83.0/copyright
    3.88 MiB  2 copies of 3.88 MiB
      bin/git
      lib/git-core/git
    2.88 MiB  2 copies of 2.88 MiB
      local/go1.24.7/test/fixedbugs/bug257.go
      local/go1.25.1/test/fixedbugs/bug257.go
  (13915 more groups)
```

## Measurements

All on a 4 vCPU cloud machine, Linux, Rust 1.97, release build.

The allocated bytes match `du -sB1` exactly: 5,123,026,944 bytes for `/usr` (81,761 files, 6 hard links), which `whither show` prints for a snapshot of it, and 519,757,824 for a Rust 1.85 toolchain. A test checks the same thing, hard links included, on every CI run on Linux.

Scanning `/usr` (4.54 GiB) took 18 to 22 s with a cold page cache, where the disk is the limit, and 1.5 s warm. The snapshot is 4.1 MiB. One core finds cut points at about 1.7 GiB/s, and chunks plus hashes at about 1.5 GiB/s with 64 KiB chunks (`cargo run --release --example throughput`).

## Where it does not help

Compiled programs mostly change completely between versions. Rust 1.85 to 1.97 on the same machine ([chart](docs/rust-1.85-to-1.97.svg)) is 616 MiB new, 488 MiB freed and 716 KiB kept: a new LLVM, a new compiler driver and new standard library metadata, all with version hashes in their names. Part of the 128 MiB growth there is mine, not Rust's: the 1.97 install has the clippy and rustfmt components and the 1.85 one does not.

Other limits:

- Every scan reads every byte. There is no cache keyed on modification times, so a second scan of an unchanged tree costs as much as the first.
- Files that change while they are read are recorded as read. A snapshot is consistent with itself, but not with any single instant.
- Copy-on-write clones (btrfs, XFS and APFS reflinks) share blocks without sharing an inode. `whither` counts them twice, as `du` does, and `dupes` lists them as duplicates.
- On Windows there is no allocated size and no hard link detection, because stable Rust does not expose either without platform calls. The "on disk" figures read 0 there.
- Memory grows with the number of distinct chunks: about 20 bytes each in the snapshot, more while diffing. A terabyte at the default size is roughly 15 million chunks.

## The pictures

Every picture above is drawn from the tool's own numbers. `cargo run --release --example readme_data -- /usr/local/go1.24.7 /usr/local/go1.25.1 /usr/local/go1.25.1/bin/go data` writes them as CSV, and `python scripts/readme_images.py data docs/img` (needs Pillow) draws them. The icicle charts come from `whither diff --svg`.

## License

MIT or Apache-2.0, at your option. The FastCDC mask table comes from fastcdc-rs; see [THIRD_PARTY.md](THIRD_PARTY.md).
