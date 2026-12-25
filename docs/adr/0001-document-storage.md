# ADR 0001 — Document storage behind a seam

## Status
Accepted (v0).

## Context
pdf0 holds PDFs for tenants. The bytes must be tenant-isolated, and the storage
backend must be swappable: an operator may want Postgres (turnkey), object storage
(S3/Azure/MinIO), or a BYO drive (SharePoint/Graph, Google Drive, Nextcloud/WebDAV).

## Decision
The server operates on document *bytes* through a `DocumentStore` trait
(`crates/server/src/store/`), never a concrete store. v0 ships one implementation,
`PgStore`: `documents` rows (`bytea`) tenant-scoped by Postgres Row-Level Security
through `zero_tenant::begin_tenant`. Metadata stored alongside the bytes is the
title, the format (`pdf`), the byte length, a `page_count` size signal and a
monotonic `version` for optimistic concurrency.

Authorization (may this user view it?) sits *above* the store, in the route
handlers, via the `zero-authz` ReBAC engine; the store enforces only tenant
isolation.

## Consequences
- A cloud/local store implements the same trait with no handler changes; the trait
  is a candidate to move to `0-libs` (`zero-docstore`) so the whole suite shares it.
- `version` is an `i64` while Postgres is the only store; it becomes an opaque
  `Rev` (e.g. an ETag) when a cloud store needs one.
