# 1. Default to 64 KiB chunks

Status: accepted

## Context

The average chunk size sets how finely content is matched and how large a
snapshot is. Backup tools that use content-defined chunking pick anything
from 8 KiB to 1 MiB, but they store the chunks; `whither` stores only their
names, so the trade is different. The question it answers is about where
gigabytes went, not about saving every kilobyte.

Measured on Go 1.24.7 against 1.25.1 (241 MiB, 14,175 files):

| avg  | kept     | snapshot |
|-----:|---------:|---------:|
| 4K   |  107 MiB | 1.35 MiB |
| 16K  | 95.5 MiB |  730 KiB |
| 64K  | 88.6 MiB |  570 KiB |
| 1M   | 86.1 MiB |  527 KiB |

Most of the extra matching at small sizes is in source files edited between
versions: at 4 KiB a file of 20 KiB is five chunks and keeps four of them
after a one-line change. For trees of large files the difference shrinks and
the snapshot cost grows, roughly 1/avg.

## Decision

Default to an average of 64 KiB, with min = avg/4 and max = 4·avg,
normalization level 1. `--avg` changes it.

## Consequences

- Snapshots of large trees stay small: 4.1 MiB for 4.5 GiB of `/usr`.
- A small edit to a small file counts the whole file as new. Users who care
  about source trees can pass `--avg 8K`.
- Snapshots with different sizes cannot be compared, and the tool says so
  instead of guessing.
