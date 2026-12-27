//! Pluggable document backing store (ADR 0001).
//!
//! The server operates on document *bytes* through this trait, never on a
//! concrete store. It is now backed by the shared content plane
//! [`zero_docstore`] (0-libs): [`docstore::SharedStore`] maps each pdf0 document
//! to one content-plane document with a single `pdf` rendition. The content
//! plane's own blob seam carries the bytes, so object storage (S3/Azure/GCS),
//! WebDAV or a filesystem are a deployment choice there, not a pdf0 concern.
//!
//! Authorization (can this user view it?) is the caller's responsibility, above
//! the store; the store enforces only tenant isolation (RLS). `version` is the
//! rendition's optimistic-concurrency counter.

pub mod docstore;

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
/// The next version is derived from the `expected` version passed to
/// [`DocumentStore::write`], so it is not carried here.
pub struct DocBody<'a> {
    pub bytes: &'a [u8],
    /// Number of pages (a cheap size signal, the PDF analogue of a word count).
    pub page_count: i32,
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
