# where-did-my-disk-go

`whither` takes snapshots of a directory tree and tells you where the space
went between two of them. It cuts every file into content-defined chunks
(FastCDC), so it can tell content that is new from content that was already
on disk somewhere else, and edits that shift bytes around inside a file do not
make the whole file look new.

`du` tells you how big things are now. This tells you what changed.

## An example

Two Go toolchains side by side in `/usr/local`. Go 1.25.1 is 45 MiB smaller
than Go 1.24.7, and the diff says why without anyone reading release notes:

```console
$ whither snap /usr/local/go1.24.7 -o go1.24.7.snap
scanned /usr/local/go1.24.7: 14175 files, 241 MiB in 0.14 s (1.71 GiB/s)
wrote go1.24.7.snap (570 KiB)
$ whither snap /usr/local/go1.25.1 -o go1.25.1.snap
$ whither diff go1.24.7.snap go1.25.1.snap --depth 3
go1.25.1.snap shrank by 45.0 MiB since go1.24.7.snap: 241 MiB to 196 MiB of file content, -44.1 MiB on disk.

  new          106 MiB  content that was nowhere in the old tree
  copied      1.10 MiB  content the old tree had at another path
  kept        88.6 MiB  content unchanged at the same path
  moved out   3.51 MiB  old content that is now at another path
  freed        149 MiB  old content that is gone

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

Two stories are in there. Most of the drop is in `pkg/tool/linux_amd64`:
1.24 shipped 18 prebuilt tools and 1.25 ships 7. The Go 1.25 release notes
say the distribution "will include fewer prebuilt tool binaries" and that the
rest are built by `go tool` when needed. And 25 trace test files moved from
`oldtrace/` to `tracev1/` without a byte changing, which `whither` reports as
a move rather than 1.09 MiB deleted and 1.09 MiB added.

`--svg` draws the same diff. Width is bytes changed, so the chart shows where
things happened rather than where the big unchanged files are:

![Icicle chart of the change from Go 1.24.7 to Go 1.25.1](docs/go-1.24-to-1.25.svg)

## What the numbers mean

Every byte of every file in the newer snapshot falls in one of three
classes. It is new if no file in the old snapshot had its chunk, copied if
the old snapshot had the chunk at another path (a move, a copy, or a file
put together from pieces of others), and kept if the same path already had
it.

Every byte of the old snapshot is likewise kept, moved out (still present,
at another path) or freed (gone). A path's growth is everything
it has now minus everything it had, and the tree shows the paths that account
for at least 2% of the growth or of the churn (`--min-share`).

Sizes are file contents (what `ls -l` shows). The "on disk" figure is
allocated space, which is what `du` counts and what fills a disk; sparse files
and directory blocks make the two differ.

## Usage

```console
$ whither snap DIR -o FILE [--avg 64K] [-x]
$ whither diff OLD NEW [--svg FILE] [--depth N] [--min-share PERCENT]
$ whither dupes SNAPSHOT_OR_DIR [--top N]
$ whither show SNAPSHOT
```

Either side of `diff` can be a directory, which is scanned on the spot with
the other side's chunking parameters. `-x` stays on one filesystem, like
`du -x`. Symbolic links are recorded and not followed. A path that cannot be
read is a warning, recorded as unreadable, and the scan goes on.

`dupes` reports repeated content in one tree, split into whole files with an
identical twin and pieces shared by files that differ. On this machine's
`/usr`:

```console
$ whither dupes /usr --top 3
scanned /usr: 81761 files, 4.54 GiB in 1.49 s (3.05 GiB/s)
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

Build it with `cargo build --release`; the binary is `target/release/whither`.
Rust 1.85 or newer.

## How it works

A scan walks the tree in sorted order, then reads and chunks files on all
cores. Each chunk is named by the first 16 bytes of its BLAKE3 hash. Hard
links are counted once, by device and inode, with the first path in sorted
order owning the bytes, which is what `du` does. The snapshot stores the
chunk table once and each file as a list of indices into it, with paths
prefix-compressed, varint integers and a BLAKE3 checksum over the whole file.
A diff is then set lookups over chunk ids, rolled up the directory tree.

The chunker is a from-scratch FastCDC (Xia et al., USENIX ATC 2016): a Gear
rolling hash, no cut in the first `min` bytes of a chunk, and a harder mask
before the target size than after it. A test checks that its cut points are
identical to those of the `fastcdc` crate at five chunk sizes and all four
normalization levels.

[docs/DESIGN.md](docs/DESIGN.md) covers the format, the accounting rules and
the limits. The decisions are in [docs/adr](docs/adr).

## Measurements

All on a 4 vCPU Intel Xeon cloud machine, Linux, Rust 1.97, release build.

Allocated bytes match `du -sB1` exactly: 5,123,026,944 bytes for `/usr`
(81,761 files, 6 hard links) and 519,757,824 for a Rust 1.85 toolchain. A
test checks the same thing, hard links included, on every CI run on Linux.

Scanning `/usr` (4.54 GiB) took 21.9 s with a cold page cache, where the disk
is the limit, and 1.5 to 1.7 s warm. The snapshot is 4.1 MiB. One core finds
cut points at about 1.7 GiB/s and chunks plus hashes at about 1.5 GiB/s with
64 KiB chunks (`cargo run --release --example throughput`).

Content-defined chunking against fixed 64 KiB blocks, measured by how much of
an edited file is found in chunks of the original
(`cargo run --release --example shift -- FILE`), on the 199 MB
`libLLVM.so` from Rust 1.97:

| edit                            | fixed blocks | FastCDC |
|---------------------------------|-------------:|--------:|
| insert 1 byte at the start      |        1.84% |  99.96% |
| insert 1 byte in the middle     |       51.38% |  99.96% |
| delete 100 bytes in the middle  |       51.32% |  99.96% |
| overwrite 1 byte in the middle  |       99.97% |  99.96% |

Fixed blocks lose everything after the edit point; the 1.84% they keep after
an insertion at the start is blocks of padding that repeat anyway. FastCDC
loses one chunk wherever the edit lands, and gives up a little on the
in-place overwrite because its chunks average more than 64 KiB.

Chunk size is a trade. Smaller chunks find more shared content and make
bigger snapshots. For the Go diff above:

| `--avg` | kept     | new      | snapshot of Go 1.24.7 |
|--------:|---------:|---------:|----------------------:|
| 4K      |  107 MiB | 87.9 MiB |              1.35 MiB |
| 16K     | 95.5 MiB | 99.4 MiB |               730 KiB |
| 64K     | 88.6 MiB |  106 MiB |               570 KiB |
| 1M      | 86.1 MiB |  109 MiB |               527 KiB |

The default is 64K; [ADR 0001](docs/adr/0001-default-chunk-size.md) has the
reasoning.

## Where it does not help

Compiled artifacts mostly change completely between versions. Rust 1.85 to
1.97 on the same machine ([chart](docs/rust-1.85-to-1.97.svg)) is 616 MiB new, 488 MiB
freed and 716 KiB kept: a new LLVM, a new compiler driver and new standard
library metadata, all with version hashes in their names. Part of the 128 MiB
growth there is mine, not Rust's: the 1.97 install has the clippy and rustfmt
components and the 1.85 one does not.

Other limits:

- Every scan reads every byte. There is no cache keyed on modification
  times, so a second scan of an unchanged tree costs as much as the first.
- Files that change while they are read are recorded as read. Sizes come
  from the bytes actually chunked, so a snapshot is consistent with itself,
  but not with any single instant.
- Copy-on-write clones (btrfs, XFS and APFS reflinks) share blocks without
  sharing an inode. `whither` counts them twice, as `du` does. `dupes` will
  list them as duplicates.
- On Windows there is no allocated size and no hard link detection, because
  stable Rust does not expose either without platform calls; the "on disk"
  figures read 0 there.
- Memory grows with the number of distinct chunks: about 20 bytes each in the
  snapshot, more while diffing. A terabyte at the default size is roughly
  15 million chunks.

## License

MIT or Apache-2.0, at your option. The FastCDC mask table comes from
fastcdc-rs; see [THIRD_PARTY.md](THIRD_PARTY.md).
