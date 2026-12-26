//! `/v1/documents` — a tenant-scoped resource with per-document sharing.
//!
//! RLS (`begin_tenant`) scopes every row to one tenant; the `zero-authz` engine
//! then decides, within the tenant, which documents a user may see or manage. A
//! document is private to its creator (its `owner`) until explicitly shared, so
//! listing and fetching are filtered by the `view` permission, and sharing needs
//! `manage`. The document body is stored as its original PDF bytes (round-tripped
//! through the PdfCraft engine) plus engine-derived metadata (page count).

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::http::header::{CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::response::IntoResponse;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;
use zero_authz::ObjectRef;

use crate::auth::require_user;
use crate::authz;
use crate::commands::DocCtx;
use crate::error::{AppError, Result};
use crate::routes::AppState;

#[derive(Serialize, utoipa::ToSchema)]
pub struct CreatedDocument {
    id: Uuid,
    title: String,
    pages: i32,
    byte_len: usize,
    /// Optimistic-concurrency token; a freshly created document is at version 1.
    version: i64,
}

/// Build a `(pdf_bytes, page_count)` pair for a new document: parse an uploaded
/// PDF, or synthesise a blank one when the body is empty ("New blank PDF").
fn pdf_or_blank(body: &Bytes) -> Result<(Vec<u8>, i32)> {
    let ctx = if body.is_empty() {
        DocCtx::new_blank().map_err(|e| AppError::Internal(anyhow::anyhow!("blank PDF: {e}")))?
    } else {
        DocCtx::open(body).map_err(|_| AppError::BadRequest("could not parse PDF"))?
    };
    let pages = ctx.page_count();
    // A signed PDF is stored as its original bytes: our normalising serialize does
    // a full rewrite, which the engine refuses on a signed file because it would
    // invalidate the signature. The bytes already parsed (doc_open succeeded), so
    // they are a valid PDF to store as-is — and the signature is preserved.
    let bytes = if !body.is_empty() && ctx.is_signed() {
        body.to_vec()
    } else {
        ctx.serialize()
            .map_err(|e| AppError::Internal(anyhow::anyhow!("serialize PDF: {e:?}")))?
    };
    Ok((bytes, pages))
}

/// Insert a new document owned by the caller; returns its id.
async fn insert_owned(
    st: &AppState,
    user: &zero_auth::CurrentUser,
    title: &str,
    bytes: &[u8],
    pages: i32,
) -> Result<Uuid> {
    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    let id: Uuid = sqlx::query_scalar(
        "insert into documents (tenant_id, title, format, byte_len, page_count, bytes) \
         values ($1, $2, 'pdf', $3, $4, $5) returning id",
    )
    .bind(user.tenant_id)
    .bind(title)
    .bind(bytes.len() as i32)
    .bind(pages)
    .bind(bytes)
    .fetch_one(&mut *tx)
    .await?;
    authz::grant_user(&mut tx, user.tenant_id, authz::DOCUMENT, id, "owner", user.user_id).await?;
    tx.commit().await?;
    Ok(id)
}

/// `POST /v1/documents` — create a document. An empty body makes a blank one-page
/// PDF; a non-empty body is parsed as PDF and stored. Caller becomes its `owner`.
#[utoipa::path(
    post, path = "/v1/documents", tag = "documents",
    request_body(content = Vec<u8>, description = "Raw PDF bytes, or empty for a blank document", content_type = "application/pdf"),
    params(("x-title" = Option<String>, Header, description = "Optional document title")),
    responses(
        (status = 200, description = "Document stored; caller is owner", body = CreatedDocument),
        (status = 400, description = "Body is not a parseable PDF"),
        (status = 401, description = "No active session"),
    ),
)]
pub async fn create(
    State(st): State<AppState>,
    session: tower_sessions::Session,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<CreatedDocument>> {
    let user = require_user(&session).await?;
    let (bytes, pages) = pdf_or_blank(&body)?;
    let title = title_from_headers(&headers).unwrap_or_else(|| "Untitled.pdf".to_string());
    let id = insert_owned(&st, &user, &title, &bytes, pages).await?;
    Ok(Json(CreatedDocument { id, title, pages, byte_len: bytes.len(), version: 1 }))
}

/// `POST /v1/documents/import` — import an uploaded PDF (a non-empty body is
/// required). Equivalent to `create` with bytes, named for clarity at the call
/// site; the title defaults from `x-filename`.
#[utoipa::path(
    post, path = "/v1/documents/import", tag = "documents",
    request_body(content = Vec<u8>, description = "Raw PDF bytes", content_type = "application/pdf"),
    params(
        ("x-title" = Option<String>, Header, description = "Optional document title"),
        ("x-filename" = Option<String>, Header, description = "Original file name (used as the title if x-title is absent)"),
    ),
    responses(
        (status = 200, description = "Document stored; caller is owner", body = CreatedDocument),
        (status = 400, description = "Body is empty or not a parseable PDF"),
        (status = 401, description = "No active session"),
    ),
)]
pub async fn import(
    State(st): State<AppState>,
    session: tower_sessions::Session,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<CreatedDocument>> {
    let user = require_user(&session).await?;
    if body.is_empty() {
        return Err(AppError::BadRequest("import requires a PDF body"));
    }
    let (bytes, pages) = pdf_or_blank(&body)?;
    let title = title_from_headers(&headers)
        .or_else(|| header_str(&headers, "x-filename"))
        .unwrap_or_else(|| "Untitled.pdf".to_string());
    let id = insert_owned(&st, &user, &title, &bytes, pages).await?;
    Ok(Json(CreatedDocument { id, title, pages, byte_len: bytes.len(), version: 1 }))
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct DocumentSummary {
    id: Uuid,
    title: String,
    format: String,
    byte_len: i32,
    page_count: i32,
    created_at: String,
    /// Optimistic-concurrency token; pass it back on a write to guard against a
    /// concurrent edit (see `routes::commands`).
    version: i64,
}

fn summary(d: &crate::store::DocSummary) -> DocumentSummary {
    DocumentSummary {
        id: d.id,
        title: d.title.clone(),
        format: d.format.clone(),
        byte_len: d.byte_len,
        page_count: d.page_count,
        created_at: d.created_at.clone(),
        version: d.version,
    }
}

/// `GET /v1/documents` — the documents in the caller's tenant that the caller may
/// `view` (RLS scopes to the tenant; authz filters within it).
#[utoipa::path(
    get, path = "/v1/documents", tag = "documents",
    responses(
        (status = 200, description = "Documents the caller may view", body = Vec<DocumentSummary>),
        (status = 401, description = "No active session"),
    ),
)]
pub async fn list(State(st): State<AppState>, session: tower_sessions::Session) -> Result<Json<Vec<DocumentSummary>>> {
    let user = require_user(&session).await?;
    let engine = {
        let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
        let engine = authz::engine_for(&st.authz, &mut tx, user.tenant_id).await?;
        tx.commit().await?;
        engine
    };
    let docs = st
        .store
        .list(user.tenant_id)
        .await?
        .iter()
        .filter(|d| {
            let obj = ObjectRef::new(authz::DOCUMENT, d.id);
            engine.check(user.tenant_id, user.user_id, authz::VIEW, &obj)
        })
        .map(summary)
        .collect();
    Ok(Json(docs))
}

/// Error unless the caller may `view` the document; returns 404 (hiding existence)
/// when they cannot, so a non-viewable document is indistinguishable from a missing
/// one.
async fn require_view(st: &AppState, user: &zero_auth::CurrentUser, id: Uuid) -> Result<()> {
    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    let engine = authz::engine_for(&st.authz, &mut tx, user.tenant_id).await?;
    let obj = ObjectRef::new(authz::DOCUMENT, id);
    let can_view = engine.check(user.tenant_id, user.user_id, authz::VIEW, &obj);
    tx.commit().await?;
    if can_view { Ok(()) } else { Err(AppError::NotFound) }
}

/// `GET /v1/documents/{id}` — one document's metadata, if the caller may view it.
#[utoipa::path(
    get, path = "/v1/documents/{id}", tag = "documents",
    params(("id" = Uuid, Path, description = "Document id")),
    responses(
        (status = 200, description = "Document metadata", body = DocumentSummary),
        (status = 404, description = "Not found, or not viewable by the caller"),
    ),
)]
pub async fn get_one(
    State(st): State<AppState>,
    session: tower_sessions::Session,
    Path(id): Path<Uuid>,
) -> Result<Json<DocumentSummary>> {
    let user = require_user(&session).await?;
    require_view(&st, &user, id).await?;
    st.store
        .head(user.tenant_id, id)
        .await?
        .as_ref()
        .map(summary)
        .map(Json)
        .ok_or(AppError::NotFound)
}

/// `GET /v1/documents/{id}/raw` — the stored PDF bytes, if the caller may view it.
/// This is the open-format export (no lock-in) and what a viewer loads.
#[utoipa::path(
    get, path = "/v1/documents/{id}/raw", tag = "documents",
    params(("id" = Uuid, Path, description = "Document id")),
    responses(
        (status = 200, description = "The stored PDF bytes", content_type = "application/pdf", body = Vec<u8>),
        (status = 404, description = "Not found, or not viewable by the caller"),
    ),
)]
pub async fn get_raw(
    State(st): State<AppState>,
    session: tower_sessions::Session,
    Path(id): Path<Uuid>,
) -> Result<impl IntoResponse> {
    let user = require_user(&session).await?;
    require_view(&st, &user, id).await?;
    let doc = st.store.read(user.tenant_id, id).await?.ok_or(AppError::NotFound)?;
    Ok(([(CONTENT_TYPE, "application/pdf".to_string())], doc.bytes))
}

/// Query for [`get_download`]: an optional target format to convert to.
#[derive(Deserialize)]
pub struct DownloadQuery {
    /// Target format (`pdf`, `docx`, `pptx`, `html`, `rtf`, `md`, `txt`); omitted
    /// means the stored PDF.
    pub format: Option<String>,
}

/// `GET /v1/documents/{id}/download[?format=ext]` — the document as a downloadable
/// file: the stored PDF by default, or converted via the engine's exporters.
#[utoipa::path(
    get, path = "/v1/documents/{id}/download", tag = "documents",
    params(
        ("id" = Uuid, Path, description = "Document id"),
        ("format" = Option<String>, Query, description = "Target format (pdf, docx, pptx, html, rtf, md, txt); default is pdf"),
    ),
    responses(
        (status = 200, description = "The document's bytes in the chosen format", body = Vec<u8>),
        (status = 400, description = "Unsupported target format"),
        (status = 404, description = "Not found, or not viewable by the caller"),
    ),
)]
pub async fn get_download(
    State(st): State<AppState>,
    session: tower_sessions::Session,
    Path(id): Path<Uuid>,
    Query(q): Query<DownloadQuery>,
) -> Result<impl IntoResponse> {
    let user = require_user(&session).await?;
    require_view(&st, &user, id).await?;
    let doc = st.store.read(user.tenant_id, id).await?.ok_or(AppError::NotFound)?;
    let title = doc.title;
    let stored_format = crate::format::normalize(&doc.format);

    let target = match q.format.as_deref() {
        None => stored_format.clone(),
        Some(f) => {
            let n = crate::format::normalize(f);
            if !crate::format::is_export_target(&n) {
                return Err(AppError::BadRequest("unsupported download format"));
            }
            n
        }
    };

    // Asking for the stored format is just the stored bytes — no re-serialise.
    // Otherwise the CPU/engine export runs on the blocking pool (off the async workers).
    let bytes = if target == stored_format {
        doc.bytes
    } else {
        let stored = doc.bytes;
        let t = target.clone();
        st.render_pool
            .run(move || DocCtx::open(&stored).and_then(|ctx| ctx.export(&t).map_err(|e| format!("{e:?}"))))
            .await
            .map_err(|e| AppError::Internal(anyhow::anyhow!("export pool: {e}")))?
            .map_err(|_| AppError::BadRequest("could not convert to the requested format"))?
    };

    let filename = format!("{}.{}", safe_stem(&title), crate::format::file_extension(&target));
    Ok((
        [
            (CONTENT_TYPE, crate::format::content_type(&target).to_string()),
            (CONTENT_DISPOSITION, format!("attachment; filename=\"{filename}\"")),
        ],
        bytes,
    ))
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct GrantReq {
    user_id: Uuid,
    /// One of `viewer`, `editor`, `owner`.
    relation: String,
}

/// `POST /v1/documents/{id}/grants` — grant a user a relation on the document.
/// Requires the caller to hold `manage` (i.e. be an owner).
#[utoipa::path(
    post, path = "/v1/documents/{id}/grants", tag = "documents",
    params(("id" = Uuid, Path, description = "Document id")),
    request_body = GrantReq,
    responses(
        (status = 200, description = "Grant applied"),
        (status = 400, description = "Unknown relation"),
        (status = 403, description = "Caller lacks manage"),
        (status = 404, description = "Not found or not viewable"),
    ),
)]
pub async fn add_grant(
    State(st): State<AppState>,
    session: tower_sessions::Session,
    Path(id): Path<Uuid>,
    Json(req): Json<GrantReq>,
) -> Result<Json<Value>> {
    if !authz::GRANTABLE.contains(&req.relation.as_str()) {
        return Err(AppError::BadRequest("relation must be viewer, editor or owner"));
    }
    let user = require_user(&session).await?;
    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    require_manage(&mut tx, &user, id).await?;
    authz::grant_user(&mut tx, user.tenant_id, authz::DOCUMENT, id, &req.relation, req.user_id).await?;
    tx.commit().await?;
    st.authz.invalidate(user.tenant_id);
    Ok(Json(json!({ "ok": true })))
}

/// `DELETE /v1/documents/{id}/grants` — revoke a user's relation. Requires `manage`.
#[utoipa::path(
    delete, path = "/v1/documents/{id}/grants", tag = "documents",
    params(("id" = Uuid, Path, description = "Document id")),
    request_body = GrantReq,
    responses(
        (status = 200, description = "Grant revoked"),
        (status = 403, description = "Caller lacks manage"),
        (status = 404, description = "Not found or not viewable"),
    ),
)]
pub async fn remove_grant(
    State(st): State<AppState>,
    session: tower_sessions::Session,
    Path(id): Path<Uuid>,
    Json(req): Json<GrantReq>,
) -> Result<Json<Value>> {
    let user = require_user(&session).await?;
    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    require_manage(&mut tx, &user, id).await?;
    authz::revoke_user(&mut tx, authz::DOCUMENT, id, &req.relation, req.user_id).await?;
    tx.commit().await?;
    st.authz.invalidate(user.tenant_id);
    Ok(Json(json!({ "ok": true })))
}

/// Error unless the caller may `manage` the document. 404 (not 403) when they
/// cannot even view it, so the endpoint does not confirm the document exists.
async fn require_manage(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    user: &zero_auth::CurrentUser,
    doc_id: Uuid,
) -> Result<()> {
    let engine = authz::load_engine(tx, user.tenant_id).await?;
    let obj = ObjectRef::new(authz::DOCUMENT, doc_id);
    if engine.check(user.tenant_id, user.user_id, authz::MANAGE, &obj) {
        Ok(())
    } else if engine.check(user.tenant_id, user.user_id, authz::VIEW, &obj) {
        Err(AppError::Forbidden)
    } else {
        Err(AppError::NotFound)
    }
}

/// A title from an optional `X-Title` header, if present and non-empty.
fn title_from_headers(headers: &HeaderMap) -> Option<String> {
    header_str(headers, "x-title")
}

/// A trimmed, non-empty request-header value (ASCII-safe), capped for safety.
fn header_str(headers: &HeaderMap, name: &str) -> Option<String> {
    let v = headers.get(name).and_then(|v| v.to_str().ok())?.trim();
    (!v.is_empty()).then(|| v.chars().take(200).collect())
}

/// A safe ASCII filename stem (no quotes, control chars or path separators), for a
/// `Content-Disposition` filename.
fn safe_stem(title: &str) -> String {
    let stem: String = title
        .trim_end_matches(".pdf")
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .take(80)
        .collect();
    let stem = stem.trim_matches('_');
    if stem.is_empty() { "document".to_string() } else { stem.to_string() }
}

#[cfg(test)]
mod tests {
    use super::safe_stem;

    #[test]
    fn safe_stem_is_sanitised() {
        assert_eq!(safe_stem("Quarterly Report.pdf"), "Quarterly_Report");
        assert_eq!(safe_stem("../../etc/passwd"), "etc_passwd");
        assert_eq!(safe_stem(""), "document");
        assert_eq!(safe_stem("///"), "document");
    }
}
