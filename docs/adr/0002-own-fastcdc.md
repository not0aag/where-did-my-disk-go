# 2. Write the chunker instead of depending on fastcdc

Status: accepted

## Context

The `fastcdc` crate is maintained, MIT licensed and correct. Using it would
have been the obvious choice for a product.

Two things pushed the other way. The cut-point search is the core of the
tool, about sixty lines, and the point of this project is to understand and
show that core. And the newest release of the crate needs Rust 1.87, above
this crate's minimum of 1.85.

## Decision

Implement FastCDC 2016 in `src/cdc.rs`, keep the published mask table so
results are comparable with other implementations, and use the crate as a
test oracle: `same_cut_points_as_the_fastcdc_crate` requires identical chunk
boundaries at five sizes and four normalization levels.

## Consequences

- No runtime dependency for chunking; the streaming reader fits the scan
  directly (a callback per chunk, a bounded buffer).
- A bug in my code shows up as a disagreement with an independent
  implementation, not as a silent drift.
- If the paper's later variant (FastCDC 2020, two bytes per step) is wanted,
  it has to be written here too.
