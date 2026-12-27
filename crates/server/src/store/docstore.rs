//! pdf0's [`DocumentStore`] seam implemented over the shared
//! [`zero_docstore::DocStore`] (0-libs). A pdf0 document is one content-plane
//! document with a single `pdf` rendition; the PDF's `page_count` lives in that
//! rendition's `meta`. This is the reference adoption of the suite content plane
//! (ADR 0001 → `zero-docstore`): the seam and every route are unchanged, only the
//! backing store moves.
//!
//! Document creation does not go through this trait — it composes the document,
//! its rendition and the owner grant in one transaction (see
//! `routes::documents::insert_owned`), using the store's transaction-accepting
//! methods so create + grant stay atomic.

use async_trait::async_trait;
use uuid::Uuid;
use zero_docstore::{DocStore, Document, Provenance, Rendition, RenditionWrite};

use super::{DocBody, DocSummary, DocumentStore, StoredDoc, Written};
use crate::error::{AppError, Result};

/// The rendition format pdf0 stores: every document has exactly one `pdf`.
pub const PDF: &str = "pdf";

/// pdf0's document store, backed by the shared content plane.
#[derive(Clone)]
pub struct SharedStore {
    inner: DocStore,
}

impl SharedStore {
    pub fn new(inner: DocStore) -> Self {
        Self { inner }
    }
}

/// Map a content-plane error onto the app error contract.
pub fn docstore_err(e: zero_docstore::DocError) -> AppError {
    AppError::Internal(anyhow::anyhow!("content store: {e}"))
}

/// pdf0's `page_count`, read from a rendition's `meta` (0 if absent/non-numeric).
fn page_count_of(meta: &serde_json::Value) -> i32 {
    meta.get("page_count")
        .and_then(serde_json::Value::as_i64)
        .unwrap_or(0) as i32
}

fn summary(doc: &Document, pdf: &Rendition) -> DocSummary {
    DocSummary {
        id: doc.id,
        title: doc.title.clone(),
        format: pdf.format.clone(),
        byte_len: pdf.byte_len as i32,
        page_count: page_count_of(&pdf.meta),
        created_at: doc.created_at.clone(),
        version: pdf.version,
    }
}

#[async_trait]
impl DocumentStore for SharedStore {
    async fn read(&self, tenant: Uuid, id: Uuid) -> Result<Option<StoredDoc>> {
        let doc = match self
            .inner
            .document(tenant, id)
            .await
            .map_err(docstore_err)?
        {
            Some(d) => d,
            None => return Ok(None),
        };
        let body = match self
            .inner
            .read_rendition(tenant, id, PDF)
            .await
            .map_err(docstore_err)?
        {
            Some(b) => b,
            None => return Ok(None),
        };
        Ok(Some(StoredDoc {
            title: doc.title,
            format: body.rendition.format,
            bytes: body.bytes,
            version: body.rendition.version,
        }))
    }

    async fn head(&self, tenant: Uuid, id: Uuid) -> Result<Option<DocSummary>> {
        let doc = match self
            .inner
            .document(tenant, id)
            .await
            .map_err(docstore_err)?
        {
            Some(d) => d,
            None => return Ok(None),
        };
        let pdf = match self
            .inner
            .head_rendition(tenant, id, PDF)
            .await
            .map_err(docstore_err)?
        {
            Some(r) => r,
            None => return Ok(None),
        };
        Ok(Some(summary(&doc, &pdf)))
    }

    async fn list(&self, tenant: Uuid) -> Result<Vec<DocSummary>> {
        let rows = self
            .inner
            .list_documents_with(tenant, PDF)
            .await
            .map_err(docstore_err)?;
        Ok(rows
            .into_iter()
            .filter_map(|(doc, pdf)| pdf.map(|pdf| summary(&doc, &pdf)))
            .collect())
    }

    async fn write(
        &self,
        tenant: Uuid,
        id: Uuid,
        body: DocBody<'_>,
        expected: i64,
    ) -> Result<Written> {
        // A new version of the same PDF rendition; `page_count` rides in `meta`.
        // zero-docstore computes the next version from `expected`, so `body.version`
        // (always `expected + 1`) is not needed here.
        let meta = serde_json::json!({ "page_count": body.page_count });
        let written = self
            .inner
            .put_rendition(
                tenant,
                id,
                RenditionWrite {
                    format: PDF,
                    bytes: body.bytes,
                    provenance: &Provenance::source(),
                    meta: &meta,
                },
                expected,
            )
            .await
            .map_err(docstore_err)?;
        Ok(match written {
            zero_docstore::Written::Ok(v) => Written::Ok(v),
            zero_docstore::Written::Conflict => Written::Conflict,
        })
    }
}
