//! Typed API client, generated from the server's OpenAPI contract
//! (`openapi-fetch` over `./api/schema`). The contract is the source of truth:
//! `pnpm gen:api` regenerates `api/schema.d.ts` from `../openapi.json`, and the
//! build fails (`gen:api:check`) if the committed schema drifts from it.
//!
//! pdf0 is server-authoritative: there is no client engine. Every edit is a
//! named command run against the stored document — `engine.execute` bridges the
//! PdfCraft engine's tool catalogue (`DocCtx::run_tool` → `Automation::call`),
//! and the server persists the edited bytes with a bumped version. So the whole
//! editing surface flows through `runTool` below.

import createClient from "openapi-fetch";
import type { paths } from "./api/schema";

export const api = createClient<paths>({ baseUrl: "/" });

export type DocumentSummary =
  paths["/v1/documents"]["get"]["responses"]["200"]["content"]["application/json"][number];

export type PageInfo =
  paths["/v1/documents/{id}/pages"]["get"]["responses"]["200"]["content"]["application/json"];

/** The signed-in principal. The API exposes only ids; the display name shown in
 *  the suite header is the email captured at sign-in (see App). */
export type Principal = { user_id: string; tenant_id: string };

/// Whether a session is active (for gating the workspace behind sign-in).
export async function currentUser(): Promise<Principal | null> {
  const { data } = await api.GET("/v1/auth/me");
  return data ?? null;
}

/** The honest outcome of one engine tool (mirrors the server's `EngineOutcome`):
 *  `ok` is whether the engine ran it without error, `changed` whether the document
 *  actually changed (so the version bumped), `message` the engine's own guidance
 *  on failure, and `result` the tool's own JSON payload. */
export type ToolOutcome = {
  ok: boolean;
  changed: boolean;
  message: string | null;
  result: unknown;
  /** The document version after the call (bumped only when a write changed it). */
  version: number;
};

/** A command run failed before the engine even saw it (auth, concurrency, a
 *  malformed request). Thrown by `runTool`; the UI shows `.message`. */
export class CommandFailed extends Error {
  constructor(
    message: string,
    readonly status: number,
    readonly conflict = false,
  ) {
    super(message);
    this.name = "CommandFailed";
  }
}

type RunResult = { version: number; result: Record<string, unknown> };

/** POST one server command and normalise the bridge's honest `EngineOutcome`
 *  envelope (`engine.execute`/`engine.read` wrap the tool's result in
 *  `{ ok, changed, message, result }`). Rejects (CommandFailed) only on a
 *  transport/authorization/conflict error; a tool the engine ran but refused
 *  resolves with `ok: false`. */
async function postCommand(
  id: string,
  command: "engine.execute" | "engine.read",
  tool: string,
  params: Record<string, unknown>,
  expectedVersion?: number,
): Promise<ToolOutcome> {
  const { data, error, response } = await api.POST("/v1/documents/{id}/commands", {
    params: { path: { id } },
    body: {
      command,
      // The contract types a command's params as an opaque object
      // (`Record<string, never>`); the real shape is per-command, so we cast.
      params: { command: tool, params } as unknown as Record<string, never>,
      ...(expectedVersion != null ? { expected_version: expectedVersion } : {}),
    },
  });
  if (error || !data) {
    const status = response?.status ?? 0;
    throw new CommandFailed(
      status === 409
        ? "This document changed in another tab. Reload and try again."
        : status === 403
          ? "You don't have permission to edit this document."
          : "The command could not be run.",
      status,
      status === 409,
    );
  }
  const body = data as RunResult;
  const inner = (body.result ?? {}) as {
    ok?: boolean;
    changed?: boolean;
    message?: string | null;
    result?: unknown;
  };
  return {
    ok: inner.ok ?? true,
    changed: inner.changed ?? false,
    message: inner.message ?? null,
    result: inner.result ?? null,
    version: body.version,
  };
}

/** Run one engine tool against a document via `engine.execute`, with optimistic
 *  concurrency (`expectedVersion` → 409 on a stale write). Resolves to the honest
 *  outcome; rejects (CommandFailed) only on a transport/authorization/conflict
 *  error — a tool the engine *ran but refused* resolves with `ok: false` so the
 *  caller can surface the engine's own message rather than a generic failure. */
export function runTool(
  id: string,
  tool: string,
  params: Record<string, unknown> = {},
  expectedVersion?: number,
): Promise<ToolOutcome> {
  return postCommand(id, "engine.execute", tool, params, expectedVersion);
}

/** Run a read-only engine tool via `engine.read`: never bumps the version and
 *  needs only `view`. The server refuses a non-read tool here. */
export function readTool(id: string, tool: string, params: Record<string, unknown> = {}): Promise<ToolOutcome> {
  return postCommand(id, "engine.read", tool, params);
}

/** A JSON-Schema node, trimmed to the subset the engine's tool schemas use. */
export type JsonSchema = {
  type?: string;
  properties?: Record<string, JsonSchema>;
  required?: string[];
  enum?: (string | number)[];
  items?: JsonSchema;
  description?: string;
  minimum?: number;
  maximum?: number;
  exclusiveMinimum?: number;
  minItems?: number;
  maxItems?: number;
  minLength?: number;
  maxLength?: number;
  default?: unknown;
};

/** One entry of the engine tool catalogue (`engine.catalogue`). */
export type EngineTool = {
  name: string;
  title: string;
  description: string;
  read_only: boolean;
  destructive: boolean;
  /** The tool's schema requires a filesystem path, so it can't run in hosted v0. */
  needs_file: boolean;
  schema: JsonSchema;
};

/** The engine's reachable tool catalogue, straight from the server (no drift). */
export async function catalogue(id: string): Promise<EngineTool[]> {
  const { data } = await api.POST("/v1/documents/{id}/commands", {
    params: { path: { id } },
    body: { command: "engine.catalogue", params: {} },
  });
  const body = data as { result?: { tools?: EngineTool[] } } | undefined;
  return body?.result?.tools ?? [];
}

/** A trimmed document overview (`document.inspect`): page count + metadata. The
 *  server shapes the engine's `doc_info`; its exact fields are passed through. */
export type Overview = {
  pages?: number;
  title?: string | null;
  author?: string | null;
  subject?: string | null;
  keywords?: string | null;
  [k: string]: unknown;
};

export async function inspect(id: string): Promise<Overview | null> {
  const { data } = await api.POST("/v1/documents/{id}/commands", {
    params: { path: { id } },
    body: { command: "document.inspect", params: {} },
  });
  const body = data as { result?: Overview } | undefined;
  return body?.result ?? null;
}

/** One `text_find` match: its page and the line rectangles (in points, top-left
 *  origin) that bound it. */
export type FindMatch = { page: number; text: string; rects: number[][] };

export async function findText(id: string, query: string): Promise<FindMatch[]> {
  const out = await readTool(id, "text_find", { query, limit: 200 });
  const r = out.result as { matches?: FindMatch[] } | null;
  // text_find returns `{ matches: [...] }` (or page-keyed entries); normalise to
  // the common shape, tolerating an engine that nests differently.
  if (r && Array.isArray(r.matches)) return r.matches;
  if (Array.isArray(r)) return r as FindMatch[];
  return [];
}

/** Page count + the version it reflects (for cache-busting page images). */
export async function pageInfo(id: string): Promise<PageInfo | null> {
  const { data } = await api.GET("/v1/documents/{id}/pages", { params: { path: { id } } });
  return data ?? null;
}

/** The URL of a page rendered to PNG at `dpi`, cache-busted on `version`. */
export function pageImageUrl(id: string, page: number, dpi: number, version: number): string {
  return `/v1/documents/${id}/pages/${page}?dpi=${dpi}&v=${version}`;
}

/** This deployment's optional-feature flags (see `/v1/capabilities`). */
export type Capabilities = { ocr: boolean; ocr_engine: string | null };

/** Fetch the deployment's capabilities, so the UI offers only what works.
 *  Falls back to all-off if the endpoint can't be reached. */
export async function capabilities(): Promise<Capabilities> {
  const { data } = await api.GET("/v1/capabilities");
  return { ocr: data?.ocr ?? false, ocr_engine: data?.ocr_engine ?? null };
}

/** The download URL for a document in an export `format` (pdf, docx, txt, …). */
export function downloadUrl(id: string, format?: string): string {
  return `/v1/documents/${id}/download${format ? `?format=${encodeURIComponent(format)}` : ""}`;
}

/** The stored result of a Compare: a new document (the newer revision with every
 *  difference marked as a review comment) plus the engine's change summary. */
export type CompareResult =
  paths["/v1/documents/{id}/compare"]["post"]["responses"]["200"]["content"]["application/json"];

/** Compare `id` (the newer revision) against another stored document `otherId`
 *  (the older one), storing the marked-up result as a new document. Mirrors
 *  word0's Compare. */
export async function compareWith(id: string, otherId: string, title?: string): Promise<CompareResult> {
  const { data, error, response } = await api.POST("/v1/documents/{id}/compare", {
    params: { path: { id } },
    body: { other_id: otherId, ...(title ? { title } : {}) },
  });
  if (error || !data) {
    throw new CommandFailed("Could not compare the documents.", response?.status ?? 0);
  }
  return data;
}

/** Like {@link compareWith}, but the older revision is uploaded PDF bytes. */
export async function compareUpload(id: string, file: File, title?: string): Promise<CompareResult> {
  const buf = await file.arrayBuffer();
  const res = await fetch(`/v1/documents/${id}/compare/upload${title ? `?title=${encodeURIComponent(title)}` : ""}`, {
    method: "POST",
    headers: { "content-type": "application/pdf" },
    body: buf,
  });
  if (!res.ok) throw new CommandFailed("Could not compare against the uploaded file.", res.status);
  return (await res.json()) as CompareResult;
}
