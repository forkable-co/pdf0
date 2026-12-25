//! Pluggable document backing store (ADR 0001).
//!
//! The server operates on document *bytes* through this trait, never on a
//! concrete store. Today the only implementation is [`pg::PgStore`] — the
//! Postgres `bytea` rows that hold documents — but the trait is the seam that
//! cloud and local stores will implement: object storage (S3/Azure/MinIO),
//! SharePoint/OneDrive (Graph), Google Drive, Nextcloud (WebDAV), or a local file
//! handed in by the client.
//!
//! Authorization (can this user view it?) is the caller's responsibility, above
//! the store; the store enforces only tenant isolation (RLS).
//!
//! The trait grows `create`/`delete` and is a candidate to move to 0-libs
//! (`zero-docstore`) so every 0-suite app shares one store seam. `version` is an
//! `i64` while Postgres is the only store; it becomes an opaque `Rev` when a cloud
//! store needs to carry an ETag instead.

pub mod pg;

use async_trait::async_trait;
use uuid::Uuid;

use crate::error::Result;

/// A document's stored bytes plus the metadata byte consumers need.
pub struct StoredDoc {
    pub title: String,
    /// The gateway format id the bytes are in (always `pdf` today).
    pub format: String,
    pub bytes: Vec<u8>,
    /// Optimistic-concurrency version.
    pub version: i64,
}

/// New bytes to persist for a document, plus the metadata stored alongside them.
pub struct DocBody<'a> {
    pub bytes: &'a [u8],
    /// Number of pages (a cheap size signal, the PDF analogue of a word count).
    pub page_count: i32,
    /// The version to store.
    pub version: i64,
}

/// Outcome of a guarded [`DocumentStore::write`].
pub enum Written {
    /// Persisted; the new stored version.
    Ok(i64),
    /// The stored version no longer matched `expected` — another writer moved it
    /// first. Not an error: the caller resyncs (a stateless write returns 409).
    Conflict,
}

/// One document's metadata, without its bytes (for list/metadata endpoints).
pub struct DocSummary {
    pub id: Uuid,
    pub title: String,
    pub format: String,
    pub byte_len: i32,
    pub page_count: i32,
    /// `created_at` rendered as text (`YYYY-MM-DD HH:MM:SS…`), as the API returns it.
    pub created_at: String,
    pub version: i64,
}

/// A backing store for document bytes, addressed by tenant + document id. The
/// server never knows which store it is talking to.
#[async_trait]
pub trait DocumentStore: Send + Sync {
    /// The document's bytes + metadata, or `None` if it does not exist in the
    /// caller's tenant.
    async fn read(&self, tenant: Uuid, id: Uuid) -> Result<Option<StoredDoc>>;

    /// One document's metadata (no bytes), or `None` if it does not exist in the
    /// caller's tenant.
    async fn head(&self, tenant: Uuid, id: Uuid) -> Result<Option<DocSummary>>;

    /// Every document in the tenant, newest first (RLS-scoped). Per-document
    /// authorization filtering is the caller's job.
    async fn list(&self, tenant: Uuid) -> Result<Vec<DocSummary>>;

    /// Persist new bytes for a document iff its stored version still equals
    /// `expected`; returns [`Written::Conflict`] (not an error) when another
    /// writer has moved it. The caller authorizes the write above the store.
    async fn write(
        &self,
        tenant: Uuid,
        id: Uuid,
        body: DocBody<'_>,
        expected: i64,
    ) -> Result<Written>;
}
