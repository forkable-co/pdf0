//! Client for **file0**, the suite's document service, and the first cross-app
//! capability over the shared content plane (0-contrib `docs/content-plane-phasing.md`
//! Phase 1b).
//!
//! When `FILE0_URL` is set, pdf0 can act on a document that lives in file0: read its
//! source rendition, run the PdfCraft engine over it, and write a derived `pdf`
//! rendition **back onto the same file0 document** — no download/upload, the bytes
//! never round-trip the browser. pdf0 calls file0 with the end user's **own**
//! Keycloak token (captured at `/enter` and kept in the session), so file0
//! authorizes the call exactly as it authorizes its own UI: `view` to read a
//! rendition, `edit` to write one. This is pdf0 acting as a *client* of file0, the
//! shape the suite's content plane is built around (file0 owns the document, its
//! renditions and their authz; other apps are editors over it).

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::response::IntoResponse;
use serde::{Deserialize, Serialize};
use tower_sessions::Session;
use uuid::Uuid;

use crate::commands::DocCtx;
use crate::error::{AppError, Result};
use crate::render_cache::RenderKey;
use crate::routes::AppState;

/// The source rendition pdf0 reads from a file0 document (its uploaded bytes).
const SOURCE: &str = "original";
/// The derived rendition pdf0 writes back.
const PDF: &str = "pdf";
/// The capability recorded as the derived rendition's producer (its lineage).
const CAPABILITY: &str = "doc.render";
/// Lineage recorded when the rendition is produced by the full pdf0 editor (1d:
/// edit a file0 document in place), as opposed to a one-shot `doc.render`.
const EDIT_CAPABILITY: &str = "pdf0.edit";
/// Session key holding the caller's raw Keycloak token, stashed at `/enter` so pdf0
/// can act on file0 as that user.
pub const S_TOKEN: &str = "id0_token";

/// A thin HTTP client for file0's content surface. Cheap to clone.
#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    base: String,
}

/// One rendition, as file0's `/renditions` endpoints return it (pdf0 reads only the
/// fields it needs: the id, to record lineage, and the format, to find the source).
#[derive(Deserialize)]
struct RenditionInfo {
    id: Uuid,
    format: String,
    #[serde(default)]
    version: i64,
}

/// One document in the file0 library, as file0's `/v1/documents` lists it. Re-exposed
/// so the shell/SPA can offer "open from the suite library".
#[derive(Deserialize, Serialize, utoipa::ToSchema)]
pub struct DocumentMeta {
    pub id: Uuid,
    pub title: String,
    pub created_at: String,
}

impl Client {
    /// Build a client for the file0 base URL (e.g. `http://acme-file0:8100`).
    pub fn new(base: String) -> Self {
        Self {
            http: reqwest::Client::new(),
            base: base.trim_end_matches('/').to_string(),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }

    /// The documents in the caller's file0 library they may view (the shared
    /// library, as file0 returns it for this user's token).
    pub async fn list_documents(&self, token: &str) -> Result<Vec<DocumentMeta>> {
        let resp = self
            .http
            .get(self.url("/v1/documents"))
            .bearer_auth(token)
            .send()
            .await
            .map_err(net)?;
        check(resp.status())?;
        resp.json().await.map_err(net)
    }

    /// A document's renditions (used to find the source rendition's id for lineage).
    async fn list_renditions(&self, token: &str, doc: Uuid) -> Result<Vec<RenditionInfo>> {
        let resp = self
            .http
            .get(self.url(&format!("/v1/documents/{doc}/renditions")))
            .bearer_auth(token)
            .send()
            .await
            .map_err(net)?;
        check(resp.status())?;
        resp.json().await.map_err(net)
    }

    /// A rendition's bytes.
    async fn read_rendition(&self, token: &str, doc: Uuid, format: &str) -> Result<Vec<u8>> {
        let resp = self
            .http
            .get(self.url(&format!("/v1/documents/{doc}/renditions/{format}")))
            .bearer_auth(token)
            .send()
            .await
            .map_err(net)?;
        check(resp.status())?;
        Ok(resp.bytes().await.map_err(net)?.to_vec())
    }

    /// The best rendition to view: the `pdf` rendition if present, else the uploaded
    /// `original`, else the first. Returns its bytes and a cache fingerprint
    /// (`format@version`) so the viewer busts its page cache when the rendition
    /// changes. 404 if the document has no renditions the caller can see.
    async fn read_viewable(&self, token: &str, doc: Uuid) -> Result<(Vec<u8>, String)> {
        let rends = self.list_renditions(token, doc).await?;
        let pick = rends
            .iter()
            .find(|r| r.format == PDF)
            .or_else(|| rends.iter().find(|r| r.format == SOURCE))
            .or_else(|| rends.first())
            .ok_or(AppError::NotFound)?;
        let fingerprint = format!("file0:{}@{}", pick.format, pick.version);
        let bytes = self.read_rendition(token, doc, &pick.format).await?;
        Ok((bytes, fingerprint))
    }

    /// Acquire (or refresh) the advisory edit lock on a document's `format`
    /// rendition, so this editor holds it live while editing in place. A `409`
    /// (another editor holds it) surfaces as `AppError::Conflict`.
    async fn acquire_lock(&self, token: &str, doc: Uuid, format: &str) -> Result<()> {
        let resp = self
            .http
            .post(self.url(&format!("/v1/documents/{doc}/locks/{format}")))
            .bearer_auth(token)
            .send()
            .await
            .map_err(net)?;
        check(resp.status())
    }

    /// Release this editor's edit lock on `format` (idempotent on file0's side).
    async fn release_lock(&self, token: &str, doc: Uuid, format: &str) -> Result<()> {
        let resp = self
            .http
            .delete(self.url(&format!("/v1/documents/{doc}/locks/{format}")))
            .bearer_auth(token)
            .send()
            .await
            .map_err(net)?;
        check(resp.status())
    }

    /// Create or replace a rendition, recording its lineage (produced-by capability
    /// + the source it derives from). Returns the rendition's new version.
    async fn put_rendition(
        &self,
        token: &str,
        doc: Uuid,
        format: &str,
        bytes: Vec<u8>,
        produced_by: &str,
        derived_from: Uuid,
    ) -> Result<i64> {
        let resp = self
            .http
            .put(self.url(&format!("/v1/documents/{doc}/renditions/{format}")))
            .bearer_auth(token)
            .header("x-produced-by", produced_by)
            .header("x-derived-from", derived_from.to_string())
            .header("x-content-type", "application/pdf")
            .body(bytes)
            .send()
            .await
            .map_err(net)?;
        check(resp.status())?;
        let info: RenditionInfo = resp.json().await.map_err(net)?;
        Ok(info.version)
    }

    /// Create a new file0 document from PDF bytes (the caller becomes its owner in
    /// file0), storing them as the `original` rendition. Returns the new document id.
    async fn create_document(&self, token: &str, title: &str, bytes: Vec<u8>) -> Result<Uuid> {
        let resp = self
            .http
            .post(self.url("/v1/documents"))
            .bearer_auth(token)
            .header("x-filename", title)
            .header("x-content-type", "application/pdf")
            .body(bytes)
            .send()
            .await
            .map_err(net)?;
        check(resp.status())?;
        let doc: DocumentMeta = resp.json().await.map_err(net)?;
        Ok(doc.id)
    }

    /// The id of the rendition new edits derive from (the `original` source, else the
    /// first rendition) — recorded as a written rendition's `derived_from` lineage.
    async fn source_rendition(&self, token: &str, doc: Uuid) -> Result<Uuid> {
        let rends = self.list_renditions(token, doc).await?;
        rends
            .iter()
            .find(|r| r.format == SOURCE)
            .or_else(|| rends.first())
            .map(|r| r.id)
            .ok_or(AppError::NotFound)
    }

    /// A document's title, looked up from the caller's library listing (file0 has no
    /// single-document metadata endpoint; the title is cosmetic for the editor).
    async fn doc_title(&self, token: &str, doc: Uuid) -> Result<String> {
        Ok(self
            .list_documents(token)
            .await?
            .into_iter()
            .find(|d| d.id == doc)
            .map(|d| d.title)
            .unwrap_or_default())
    }
}

fn net(e: reqwest::Error) -> AppError {
    AppError::Internal(anyhow::anyhow!("file0 call failed: {e}"))
}

/// Map a file0 HTTP status onto pdf0's error contract — authorization decisions
/// made by file0 surface to pdf0's caller unchanged.
fn check(status: reqwest::StatusCode) -> Result<()> {
    if status.is_success() {
        return Ok(());
    }
    match status.as_u16() {
        401 => Err(AppError::Unauthorized),
        403 => Err(AppError::Forbidden),
        404 => Err(AppError::NotFound),
        409 => Err(AppError::Conflict("the document is being edited by someone else")),
        other => Err(AppError::Internal(anyhow::anyhow!(
            "file0 returned HTTP {other}"
        ))),
    }
}

/// What the render capability produced.
#[derive(Serialize, utoipa::ToSchema)]
pub struct RenderOut {
    /// The rendition format written back to file0 (`pdf`).
    pub format: String,
    /// Size of the produced PDF in bytes.
    pub bytes: usize,
    /// Page count of the produced PDF.
    pub pages: i64,
}

/// `GET /v1/file0/documents` — the suite document library (file0), as this user may
/// view it, so pdf0's UI can offer "open from the suite library" instead of only its
/// own documents. Requires a signed-in suite session (a token to forward to file0).
#[utoipa::path(get, path = "/v1/file0/documents", tag = "content-plane",
    responses((status = 200, body = [DocumentMeta]), (status = 401), (status = 500)))]
pub async fn library(
    State(st): State<AppState>,
    session: Session,
) -> Result<Json<Vec<DocumentMeta>>> {
    let _user = crate::auth::require_user(&session).await?;
    let client = st
        .file0
        .as_ref()
        .ok_or_else(|| AppError::Internal(anyhow::anyhow!("FILE0_URL is not configured")))?;
    let token: String = session
        .get(S_TOKEN)
        .await
        .ok()
        .flatten()
        .ok_or(AppError::Unauthorized)?;
    Ok(Json(client.list_documents(&token).await?))
}

/// `POST /v1/file0/documents/{id}/render` — the `doc.render` capability over a
/// shared document. Reads the document's source rendition from file0, runs it
/// through the PdfCraft engine, and writes the resulting `pdf` rendition back onto
/// the same file0 document, with provenance. The caller must be signed in (a suite
/// session) and hold `edit` on the document (enforced by file0).
#[utoipa::path(post, path = "/v1/file0/documents/{id}/render", tag = "content-plane",
    responses(
        (status = 200, body = RenderOut),
        (status = 400, description = "source is not a parseable PDF"),
        (status = 401, description = "not signed in with a suite token"),
        (status = 403, description = "not authorized on the document in file0"),
        (status = 404, description = "no such document or source rendition"),
        (status = 500, description = "FILE0_URL not configured"),
    ))]
pub async fn render(
    State(st): State<AppState>,
    session: Session,
    Path(doc): Path<Uuid>,
) -> Result<Json<RenderOut>> {
    // Must be signed in, and via a suite token (so we have one to forward to file0).
    let _user = crate::auth::require_user(&session).await?;
    let client = st
        .file0
        .as_ref()
        .ok_or_else(|| AppError::Internal(anyhow::anyhow!("FILE0_URL is not configured")))?;
    let token: String = session
        .get(S_TOKEN)
        .await
        .ok()
        .flatten()
        .ok_or(AppError::Unauthorized)?;

    // Find the source rendition (for its id → lineage) and read its bytes.
    let rends = client.list_renditions(&token, doc).await?;
    let source = rends
        .iter()
        .find(|r| r.format == SOURCE)
        .ok_or(AppError::NotFound)?;
    let bytes = client.read_rendition(&token, doc, SOURCE).await?;

    // Run the engine: parse + re-serialize to a normalized PDF rendition.
    let ctx = DocCtx::open(&bytes).map_err(|_| AppError::BadRequest("source is not a parseable PDF"))?;
    let pages = ctx.page_count() as i64;
    let out = ctx
        .serialize()
        .map_err(|e| AppError::Internal(anyhow::anyhow!("pdf render failed: {e:?}")))?;
    let n = out.len();

    client
        .put_rendition(&token, doc, PDF, out, CAPABILITY, source.id)
        .await?;
    Ok(Json(RenderOut {
        format: PDF.to_string(),
        bytes: n,
        pages,
    }))
}

/// Build a per-request file0-backed document store for the caller: the file0 client
/// plus the caller's forwarded token. pdf0 keeps no store of its own — every document
/// operation (list/read/write/create) runs against file0 as this user, which
/// authorizes it, so file0 is the single store (see [`File0Store`]).
pub async fn store_for(st: &AppState, session: &Session) -> Result<File0Store> {
    let (client, token) = ctx(st, session).await?;
    Ok(File0Store::new(client.clone(), token))
}

/// `POST /v1/file0/documents/{id}/lock` — acquire or refresh this editor's live
/// edit lock on the document's `pdf` rendition. Called when opening for edit and as
/// a heartbeat while the editor is open, so the lease never lapses mid-session. A
/// `409` means another editor holds it.
#[utoipa::path(post, path = "/v1/file0/documents/{id}/lock", tag = "content-plane",
    responses((status = 204), (status = 401), (status = 403), (status = 409), (status = 500)))]
pub async fn lock(
    State(st): State<AppState>,
    session: Session,
    Path(doc): Path<Uuid>,
) -> Result<axum::http::StatusCode> {
    crate::auth::require_user(&session).await?;
    let (client, token) = ctx(&st, &session).await?;
    client.acquire_lock(&token, doc, PDF).await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// `DELETE /v1/file0/documents/{id}/lock` — release this editor's live edit lock on
/// close. Idempotent: releasing a lock you do not hold still succeeds.
#[utoipa::path(delete, path = "/v1/file0/documents/{id}/lock", tag = "content-plane",
    responses((status = 204), (status = 401), (status = 500)))]
pub async fn unlock(
    State(st): State<AppState>,
    session: Session,
    Path(doc): Path<Uuid>,
) -> Result<axum::http::StatusCode> {
    crate::auth::require_user(&session).await?;
    let (client, token) = ctx(&st, &session).await?;
    client.release_lock(&token, doc, PDF).await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// The file0 client + the caller's forwarded token, or an error if file0 isn't
/// configured / there is no suite token in the session.
async fn ctx<'a>(st: &'a AppState, session: &Session) -> Result<(&'a Client, String)> {
    let client = st
        .file0
        .as_deref()
        .ok_or_else(|| AppError::Internal(anyhow::anyhow!("FILE0_URL is not configured")))?;
    let token: String = session
        .get(S_TOKEN)
        .await
        .ok()
        .flatten()
        .ok_or(AppError::Unauthorized)?;
    Ok((client, token))
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct FilePageInfo {
    /// Number of pages in the viewable rendition.
    pub count: i32,
    /// Cache-busting fingerprint (changes when the rendition changes).
    pub fingerprint: String,
}

/// `GET /v1/file0/documents/{id}/pages` — page count of a file0 document's viewable
/// rendition (so pdf0 can view a file0 document **in place**, without importing it).
#[utoipa::path(get, path = "/v1/file0/documents/{id}/pages", tag = "content-plane",
    responses((status = 200, body = FilePageInfo), (status = 401), (status = 404)))]
pub async fn pages(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
) -> Result<Json<FilePageInfo>> {
    let _user = crate::auth::require_user(&session).await?;
    let (client, token) = ctx(&st, &session).await?;
    let (bytes, fingerprint) = client.read_viewable(&token, id).await?;
    let count = st
        .render_pool
        .run(move || DocCtx::open(&bytes).map(|c| c.page_count()))
        .await
        .map_err(|e| AppError::Internal(anyhow::anyhow!("open pool: {e}")))?
        .map_err(|_| AppError::NotFound)?;
    Ok(Json(FilePageInfo { count, fingerprint }))
}

#[derive(Deserialize)]
pub struct FilePageQuery {
    #[serde(default)]
    dpi: Option<f64>,
    #[serde(default, rename = "v")]
    _v: Option<String>,
}

/// `GET /v1/file0/documents/{id}/pages/{page}` — one page (1-based) of a file0
/// document rendered to PNG, via pdf0's engine over the bytes fetched from file0.
#[utoipa::path(get, path = "/v1/file0/documents/{id}/pages/{page}", tag = "content-plane",
    responses((status = 200, content_type = "image/png", body = Vec<u8>), (status = 401), (status = 404)))]
pub async fn page_png(
    State(st): State<AppState>,
    session: Session,
    Path((id, page)): Path<(Uuid, u32)>,
    Query(q): Query<FilePageQuery>,
) -> Result<impl IntoResponse> {
    let _user = crate::auth::require_user(&session).await?;
    if page < 1 {
        return Err(AppError::NotFound);
    }
    let dpi = q.dpi.filter(|d| d.is_finite()).unwrap_or(96.0).clamp(24.0, 600.0);
    let (client, token) = ctx(&st, &session).await?;
    let (bytes, fingerprint) = client.read_viewable(&token, id).await?;
    let key = RenderKey {
        doc: id,
        page: page as usize,
        fingerprint,
        scale_bits: (dpi as f32).to_bits(),
    };
    let png = if let Some(hit) = st.render_cache.get(&key) {
        hit
    } else {
        let rendered = st
            .render_pool
            .run(move || {
                DocCtx::open(&bytes).and_then(|c| c.render_png(page, dpi).map_err(|e| format!("{e:?}")))
            })
            .await
            .map_err(|e| AppError::Internal(anyhow::anyhow!("render pool: {e}")))?
            .map_err(|_| AppError::NotFound)?;
        let arc = Arc::new(rendered);
        st.render_cache.insert(key, arc.clone());
        arc
    };
    Ok((
        [
            (CONTENT_TYPE, "image/png".to_string()),
            (CACHE_CONTROL, "private, max-age=31536000, immutable".to_string()),
        ],
        png.to_vec(),
    ))
}

/// A [`crate::store::DocumentStore`] backed by **file0** over HTTP, carrying one
/// caller's token. Built per request (the token is the caller's own), so pdf0 keeps
/// no documents of its own — file0 is the single store, and authorizes every call by
/// that token (a 403/404 from file0 surfaces unchanged). The optional edit lock
/// (`…/lock`) serialises writers; file0's rendition version is the concurrency token.
pub struct File0Store {
    client: Client,
    token: String,
}

impl File0Store {
    pub fn new(client: Client, token: String) -> Self {
        Self { client, token }
    }

    /// Create a new file0 document from PDF bytes; the caller owns it in file0.
    pub async fn create(&self, title: &str, bytes: Vec<u8>) -> Result<Uuid> {
        self.client.create_document(&self.token, title, bytes).await
    }
}

/// The version from a `read_viewable` fingerprint (`file0:{format}@{version}`).
fn version_of(fingerprint: &str) -> i64 {
    fingerprint
        .rsplit('@')
        .next()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

#[async_trait::async_trait]
impl crate::store::DocumentStore for File0Store {
    async fn read(&self, _tenant: Uuid, id: Uuid) -> Result<Option<crate::store::StoredDoc>> {
        let (bytes, fingerprint) = match self.client.read_viewable(&self.token, id).await {
            Ok(v) => v,
            Err(AppError::NotFound) => return Ok(None),
            Err(e) => return Err(e),
        };
        let title = self.client.doc_title(&self.token, id).await.unwrap_or_default();
        Ok(Some(crate::store::StoredDoc {
            title,
            format: PDF.to_string(),
            bytes,
            version: version_of(&fingerprint),
        }))
    }

    async fn head(&self, tenant: Uuid, id: Uuid) -> Result<Option<crate::store::DocSummary>> {
        // file0 has no single-document metadata endpoint, so read the bytes and
        // derive the page count (the same thing every stored-bytes consumer does).
        let Some(doc) = self.read(tenant, id).await? else {
            return Ok(None);
        };
        let byte_len = doc.bytes.len() as i32;
        let page_count = DocCtx::open(&doc.bytes).map(|c| c.page_count()).unwrap_or(0);
        Ok(Some(crate::store::DocSummary {
            id,
            title: doc.title,
            format: PDF.to_string(),
            byte_len,
            page_count,
            created_at: String::new(),
            version: doc.version,
        }))
    }

    async fn list(&self, _tenant: Uuid) -> Result<Vec<crate::store::DocSummary>> {
        let docs = self.client.list_documents(&self.token).await?;
        Ok(docs
            .into_iter()
            .map(|d| crate::store::DocSummary {
                id: d.id,
                title: d.title,
                format: PDF.to_string(),
                byte_len: 0,
                page_count: 0,
                created_at: d.created_at,
                version: 0,
            })
            .collect())
    }

    async fn write(
        &self,
        _tenant: Uuid,
        id: Uuid,
        body: crate::store::DocBody<'_>,
        _expected: i64,
    ) -> Result<crate::store::Written> {
        // The edit lock gives single-writer semantics; file0's own optimistic guard
        // on the rendition PUT is the backstop — a lost race (or another editor's
        // live lock) comes back as 409, surfaced here as a store Conflict.
        let source = self.client.source_rendition(&self.token, id).await?;
        match self
            .client
            .put_rendition(&self.token, id, PDF, body.bytes.to_vec(), EDIT_CAPABILITY, source)
            .await
        {
            Ok(version) => Ok(crate::store::Written::Ok(version)),
            Err(AppError::Conflict(_)) => Ok(crate::store::Written::Conflict),
            Err(e) => Err(e),
        }
    }
}
