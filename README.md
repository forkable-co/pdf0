<p align="center">
  <img src=".github/banner.svg" alt="pdf0 — pdf workspace" width="100%">
</p>

<p align="center">
  <img src="https://img.shields.io/badge/pdf%20workspace-dc2626?style=flat-square&labelColor=dc2626" alt="pdf workspace">&nbsp;
  <img src="https://img.shields.io/badge/license-MPL--2.0-2563eb?style=flat-square" alt="MPL-2.0">&nbsp;
  <img src="https://img.shields.io/badge/deploy-self--hosted-16a34a?style=flat-square" alt="self-hosted">&nbsp;
  <img src="https://img.shields.io/badge/stack-Rust%20·%20React-475569?style=flat-square" alt="Rust · React">&nbsp;
  <a href="https://github.com/forkable-co/suite"><img src="https://img.shields.io/badge/%E2%AC%A2%20forkable%20suite-dc2626?style=flat-square&labelColor=0b1020" alt="part of the forkable suite"></a>
</p>

**Multi-tenant, self-hostable web PDF service** — the [PdfCraft](https://github.com/storytold/pdfcraft)
PDF engine driven server-side on the forkable platform (Rust · Axum · Postgres with
Row-Level Security), with per-document sharing and the engine's full headless
command catalogue. Part of the **0-suite** for NGOs.

pdf0 is a server-side fork of the PdfCraft desktop app: the egui GUI is not carried
over — the viewing/editing surface is a React SPA, and every action is a headless
engine command so it is equally drivable from an API, a CLI or an agent.

## What it does (v0)

- **Open / import PDFs** into a tenant, stored verbatim as their PDF bytes.
- **Render** any page to PNG server-side (the same renderer the desktop app uses),
  with a content-addressed page cache.
- **Inspect** a document (pages, metadata, form/annotation/font counts) and
  **extract text**.
- **Export / download** to PDF, Word (`docx`), PowerPoint (`pptx`), HTML, RTF,
  Markdown or plain text — no lock-in.
- **Edit** through the engine's ~230-tool catalogue (`engine.execute`): rotate,
  delete, reorder and insert pages, add text/images, annotate, redact, fill forms,
  set metadata, optimise, watermark, … — each a named, write-gated command with
  optimistic-concurrency versioning.
- **Share** per document with `viewer` / `editor` / `owner` grants (ReBAC), inside
  structural tenant isolation (Postgres RLS; the app connects as a NOSUPERUSER role).
- **Single sign-on**: optionally accept id0 / Keycloak tokens for suite-wide login,
  or run standalone with its own password login.

## Architecture

```
React SPA  ──HTTP──▶  pdf0-server (Axum)
                         │  session auth (zero-auth) · RLS tenant tx (zero-tenant)
                         │  per-document ReBAC (zero-authz) · command registry (zero-command)
                         ▼
                      DocCtx ──▶ pdfcraft-automation (Automation::call)  ──▶  PdfCraft engine
                         │                                                     (open/render/edit/export)
                         ▼
                      DocumentStore seam ──▶ Postgres (bytea rows, RLS)
```

- `crates/server` — the Axum backend (auth, authz, documents, pages, commands,
  store, render pool/cache).
- `crates/pdf0-doc` — the shared engine-only format gateway + read-model shapers.
- `web/` — the React + Vite + TypeScript SPA (a minimal viewer in v0).
- `charts/pdf0` — the Helm chart; `vendor/` — the engine's patched crates pdf0
  must vendor (see NOTICE).

See [`AGENTS.md`](AGENTS.md) for the full engineering standards and the
`## This repository — pdf0` section, and `docs/adr/` for the architecture decisions.

## Run it locally

```sh
docker compose up -d                      # Postgres with the NOSUPERUSER app role
export DATABASE_URL=postgres://pdf0_app:pdf0_app@localhost:5432/pdf0
cargo run -p pdf0-server                  # serves on 127.0.0.1:8099
cd web && pnpm install && pnpm build      # build the SPA (served under /app)
```

Then `POST` a PDF to `/v1/documents/import`, or sign up at `/v1/auth/signup`.

## Develop

```sh
cargo clippy --all-targets -- -D warnings
cargo test                                 # unit tests (no DB)
cargo test -- --ignored                    # RLS integration tier (needs Postgres)
cargo run -p pdf0-server -- openapi > openapi.json   # regenerate the contract
cargo run -p pdf0-server -- probe          # dump the engine tool catalogue (dev aid)
```

## Deploy

Standalone: `helm install pdf0 charts/pdf0 --set postgresql.superuserPassword=… --set postgresql.appPassword=…`.
As part of the suite (shared sign-in via Keycloak + id0 + the gateway): enable
`pdf0` in the [`suite`](https://github.com/forkable-co/suite) umbrella chart.

## Licence

MPL-2.0 (see `LICENSE`). PdfCraft and its dependencies are MIT/Apache-2.0; vendored
crates keep their own notices (see `NOTICE` / `THIRD-PARTY-NOTICES.txt`).

## Part of the forkable suite

`pdf0` is one piece of the **[forkable suite](https://github.com/forkable-co/suite)** — a self-hostable alternative to Microsoft&nbsp;365 / Google&nbsp;Workspace, built for NGOs and the social sector. One sign-in (Keycloak), one content plane (file0), your server.

[suite](https://github.com/forkable-co/suite) · [gateway](https://github.com/forkable-co/gateway) · [id0](https://github.com/forkable-co/id0) · [file0](https://github.com/forkable-co/file0) · [word0](https://github.com/forkable-co/word0) · [grid0](https://github.com/forkable-co/grid0) · [plan0](https://github.com/forkable-co/plan0) · [type0](https://github.com/forkable-co/type0)
