# ADR 0002 — Headless command bridge over the PdfCraft engine

## Status
Accepted (v0).

## Context
The PdfCraft desktop app drives a rich engine through egui. pdf0 carries none of
the GUI: it must run the same engine server-side, expose every action to HTTP (and
later a CLI/agent surface), and gate writes. The engine ships a headless tool set,
`pdfcraft_automation::Automation` — `tools()` lists ~230 tools and
`call(name, args)` runs one — that works on files under a confinement root.

## Decision
Every action is a named `zero-command` (`crates/server/src/commands.rs`) run
against a `DocCtx`: a per-request `Automation` whose confinement root holds the one
open document (opened from the stored bytes).

- `engine.execute` bridges the **entire** tool catalogue (`DocCtx::run_tool` →
  `Automation::call`), with the managed document id injected. It is **write-gated**
  (`edit`) and reports an honest outcome (`ok` / `changed` from the engine's own
  `dirty` flag / `result`).
- `engine.commands` lists the catalogue (`command_list`); `document.inspect` and
  `document.text` are reads.
- **Fencing:** `engine.execute` refuses the session/file tools (`doc_open`,
  `doc_save`, `doc_combine`, `doc_export_*`, …) and any argument that names a path
  (`path`/`paths`/`files`/…), so a command can only touch the managed document,
  never the filesystem. Session/file operations are the server's own routes
  (`/import`, `/download`), not caller-reachable tools.
- **Rendering & export** (`page_render`, `doc_export_office`, `doc_export_text`,
  `doc_save`) are reached through typed `DocCtx` methods, not `engine.execute`.

v0 opens a fresh `DocCtx` per request (stateless); a per-request render cache keyed
by `(document, page, version, dpi)` keeps repeat reads cheap, and renders run on a
bounded blocking pool so a burst never starves the async runtime.

## Consequences
- The same registry is drivable by HTTP today and a CLI/MCP surface later.
- Warm per-`(tenant, document)` sessions with write-behind + live SSE patch
  channels are a later slice; the stateless model keeps v0 simple and correct.
