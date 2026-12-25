# ADR 0003 — The engine fork and its patch pins

## Status
Accepted (v0).

## Context
0-suite rule 9: an app's git dependencies come only from `forkable-co`, so the app
controls availability and can patch upstream. PdfCraft lives at
`storytold/pdfcraft`; its engine depends on `storytold/craft-libs`.

A subtlety: the PdfCraft engine's own `[patch.crates-io]` table (which points
`hayro*`, `krilla`, `linesweeper`, and the vendored `lopdf`/`vello_*` at the right
forks) is **not inherited** by a git-dependency consumer. Without replicating the
relevant subset, the engine's PDF read/raster path fails to compile (the craft-libs
`pdf` crate is written against storytold's forked `hayro`, which in turn needs the
patched Vello that adds `set_max_coverage`/`coverage_full`).

## Decision
- Fork `storytold/pdfcraft` → `forkable-co/pdfcraft`; depend on `pdfcraft-engine`
  and `pdfcraft-automation` pinned to one `rev`. `pdfcraft-automation` is taken
  `default-features = false` to drop the MCP stdio transport (pdf0 exposes the
  registry over HTTP).
- Mirror the **headless subset** of the engine's patch table in pdf0's root
  manifest: the `hayro`/`hayro-interpret`/`hayro-syntax`/`hayro-jbig2` git pins at
  the craft-libs rev, plus the vendored `lopdf`/`vello_common`/`vello_cpu` under
  `vendor/` (copied byte-for-byte from the engine, MIT/Apache-2.0, recorded in
  `NOTICE`). The egui/winit/krilla/linesweeper patches are **omitted** — pdf0 pulls
  in no GUI and cargo warns on an unused patch.
- A `rev` move (engine or 0-libs) is its own PR (versioning.md).

## Consequences
- A clean checkout resolves and compiles with no external path-deps beyond the
  vendored crates.
- If a future engine feature pulls in `krilla`/`linesweeper`/another `hayro-*`, add
  the matching pin back (cargo's "unused patch" warning flags the reverse).
