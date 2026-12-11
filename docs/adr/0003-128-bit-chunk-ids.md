# 3. Name chunks by 128 bits of BLAKE3

Status: accepted

## Context

Chunk ids are compared, never trusted to reconstruct data: a collision makes
a report attribute some bytes wrongly and does nothing else. The chunk table
is most of a snapshot's size for trees of large files.

BLAKE3 is fast enough not to matter next to reading the disk (it runs at
several GiB/s on one core here for large inputs, and at about 1.5 GiB/s
combined with chunking at 64 KiB), and it is a cryptographic hash, so
crafting two chunks with the same id is not practical even for someone
trying.

## Decision

Store the first 16 bytes of each chunk's BLAKE3 hash.

## Consequences

- With n chunks the chance of any collision is about n^2 / 2^129: around
  2^-61 for a petabyte at 64 KiB.
- The table entry is 16 bytes plus a varint length, instead of 32 plus.
- The format has a version byte, so a later change to full hashes would be a
  new version rather than a silent reinterpretation.
