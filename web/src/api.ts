//! Typed API client, generated from the server's OpenAPI contract
//! (`openapi-fetch` over `./api/schema`). The contract is the source of truth:
//! `pnpm gen:api` regenerates `api/schema.d.ts` from `../openapi.json`, and the
//! build fails (`gen:api:check`) if the committed schema drifts from it.

import createClient from "openapi-fetch";
import type { paths } from "./api/schema";

export const api = createClient<paths>({ baseUrl: "/" });

export type DocumentSummary =
  paths["/v1/documents"]["get"]["responses"]["200"]["content"]["application/json"][number];

export type PageInfo =
  paths["/v1/documents/{id}/pages"]["get"]["responses"]["200"]["content"]["application/json"];

/// Whether a session is active (for gating the uploader/list behind sign-in).
export async function currentUser(): Promise<{ user_id: string; tenant_id: string } | null> {
  const { data } = await api.GET("/v1/auth/me");
  return data ?? null;
}
