# AGENTS.md — sunspec-kit

SunSpec information models for Rust, sans-I/O: device discovery, model decoding with scale factors, and DER controls for inverters, batteries and meters. `README.md` describes the product and `site/content/docs/` the guides; this file
holds the standing rules for an agent.

## Ground rules

- **Breaking changes are fine** until 1.0: hard cuts, a note in `CHANGELOG.md`.
- **Some working directories are gitignored** (design notes, specifications, feedback
  files). Nothing published may point into them.
- **Docs and comments state current truth only.** History goes in `CHANGELOG.md`.
- **Own code, the published definitions and the specification.** The core moves from `ems-drv` (same author, MIT OR Apache-2.0); models are generated from the SunSpec Alliance's published definitions (Apache-2.0, a pinned release, its notice kept). pysunspec2 and the `sunspec` crate are references for results only; no code is copied.
- **Cite the source** of every method and equation in doc comments (author, year, section).

## Invariants

- `unsafe_code` forbidden, MSRV 1.85, MIT OR Apache-2.0 for every dependency.
- A point is decoded with its scale factor and not-implemented marker applied, or refused with a reason; never a raw register passed off as a value.

## Build and test

```bash
just ci     # test, lint, deny: the gate
just site   # the documentation site
```
