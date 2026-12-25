//! `/v1/documents/{id}/pages` — the document's pages rasterised to PNG, plus the
//! structured reads (`inspect`, `text`).
//!
//! This is the WYSIWYG substrate for the web viewer: the same PdfCraft renderer
//! the desktop app uses, exposed one page at a time as a PNG. Pages are **1-based**
//! (the engine's own numbering). v0 opens the stored PDF per request; a render
//! cache in front (keyed by document + page + version + dpi) means a page is
//! rasterised once and reused across viewers until the document changes.
//!
//! Authorization matches the rest of the resource: `view`, with 404 hiding a
//! non-viewable document.

use axum::extract::{Path, Query, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::response::IntoResponse;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use uuid::Uuid;
use zero_authz::ObjectRef;

use crate::auth::require_user;
use crate::authz;
use crate::commands::DocCtx;
use crate::error::{AppError, Result};
use crate::render_cache::RenderKey;
use crate::routes::AppState;

/// Load the stored document after a `view` check (404 if the caller can't see it
/// or it doesn't exist). Returns the bytes and the stored version.
async fn load_viewable(st: &AppState, user: &zero_auth::CurrentUser, id: Uuid) -> Result<(Vec<u8>, i64)> {
    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    let engine = authz::engine_for(&st.authz, &mut tx, user.tenant_id).await?;
    let obj = ObjectRef::new(authz::DOCUMENT, id);
    let can_view = engine.check(user.tenant_id, user.user_id, authz::VIEW, &obj);
    tx.commit().await?;
    if !can_view {
        return Err(AppError::NotFound);
    }
    let stored = st.store.read(user.tenant_id, id).await?.ok_or(AppError::NotFound)?;
    Ok((stored.bytes, stored.version))
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct PageInfo {
    /// Number of pages (at least 1 for a valid PDF).
    pub count: i32,
    /// The document version these pages reflect; the viewer cache-busts page image
    /// URLs on it (an edit bumps the version, so changed pages refetch).
    pub version: i64,
}

/// `GET /v1/documents/{id}/pages` — how many pages the document has.
#[utoipa::path(
    get, path = "/v1/documents/{id}/pages", tag = "documents",
    params(("id" = Uuid, Path, description = "Document id")),
    responses(
        (status = 200, description = "Page count and the version it reflects", body = PageInfo),
        (status = 404, description = "Not found or not viewable"),
    ),
)]
pub async fn page_info(
    State(st): State<AppState>,
    session: tower_sessions::Session,
    Path(id): Path<Uuid>,
) -> Result<axum::Json<PageInfo>> {
    let user = require_user(&session).await?;
    let (bytes, version) = load_viewable(&st, &user, id).await?;
    let count = st
        .render_pool
        .run(move || DocCtx::open(&bytes).map(|c| c.page_count()))
        .await
        .map_err(|e| AppError::Internal(anyhow::anyhow!("open pool: {e}")))?
        .map_err(|_| AppError::Internal(anyhow::anyhow!("stored document failed to parse")))?;
    Ok(axum::Json(PageInfo { count, version }))
}

#[derive(Deserialize)]
pub struct PageQuery {
    /// Render resolution in DPI. Clamped to a sane range; defaults to 96.
    #[serde(default)]
    dpi: Option<f64>,
    /// Cache-busting marker (the document version); changes the URL so the browser
    /// refetches. Read only by the cache — ignored by the server.
    #[serde(default, rename = "v")]
    _v: Option<String>,
}

const MIN_DPI: f64 = 24.0;
const MAX_DPI: f64 = 600.0;
const DEFAULT_DPI: f64 = 96.0;

/// `GET /v1/documents/{id}/pages/{page}` — one page (1-based) rendered to PNG.
#[utoipa::path(
    get, path = "/v1/documents/{id}/pages/{page}", tag = "documents",
    params(
        ("id" = Uuid, Path, description = "Document id"),
        ("page" = u32, Path, description = "1-based page number"),
        ("dpi" = Option<f64>, Query, description = "Render resolution (24–600, default 96)"),
    ),
    responses(
        (status = 200, description = "The page rendered to PNG", content_type = "image/png", body = Vec<u8>),
        (status = 404, description = "Document not viewable, or page out of range"),
    ),
)]
pub async fn page_png(
    State(st): State<AppState>,
    session: tower_sessions::Session,
    Path((id, page)): Path<(Uuid, u32)>,
    Query(q): Query<PageQuery>,
) -> Result<impl IntoResponse> {
    let user = require_user(&session).await?;
    if page < 1 {
        return Err(AppError::NotFound);
    }
    let dpi = q.dpi.filter(|d| d.is_finite()).unwrap_or(DEFAULT_DPI).clamp(MIN_DPI, MAX_DPI);
    let (bytes, version) = load_viewable(&st, &user, id).await?;

    let key = RenderKey {
        doc: id,
        page: page as usize,
        fingerprint: version.to_string(),
        scale_bits: (dpi as f32).to_bits(),
    };
    let png = if let Some(hit) = st.render_cache.get(&key) {
        hit
    } else {
        let rendered = st
            .render_pool
            .run(move || DocCtx::open(&bytes).and_then(|c| c.render_png(page, dpi).map_err(|e| format!("{e:?}"))))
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
            // Immutable per version+dpi: the viewer cache-busts via `?v=`.
            (CACHE_CONTROL, "private, max-age=31536000, immutable".to_string()),
        ],
        png.to_vec(),
    ))
}

/// `GET /v1/documents/{id}/inspect` — a trimmed overview of the document (pages,
/// metadata, form/annotation/font counts). View-gated, stateless.
#[utoipa::path(
    get, path = "/v1/documents/{id}/inspect", tag = "documents",
    params(("id" = Uuid, Path, description = "Document id")),
    responses(
        (status = 200, description = "Document overview"),
        (status = 404, description = "Document not viewable"),
    ),
)]
pub async fn document_inspect(
    State(st): State<AppState>,
    session: tower_sessions::Session,
    Path(id): Path<Uuid>,
) -> Result<axum::Json<serde_json::Value>> {
    let user = require_user(&session).await?;
    let (bytes, _version) = load_viewable(&st, &user, id).await?;
    let model = st
        .render_pool
        .run(move || DocCtx::open(&bytes).and_then(|c| c.inspect().map_err(|e| format!("{e:?}"))))
        .await
        .map_err(|e| AppError::Internal(anyhow::anyhow!("inspect pool: {e}")))?
        .map_err(|_| AppError::Internal(anyhow::anyhow!("stored document failed to parse")))?;
    Ok(axum::Json(model))
}

#[derive(Deserialize)]
pub struct TextQuery {
    /// Comma-separated 1-based page numbers (default: all pages).
    #[serde(default)]
    pages: Option<String>,
}

/// `GET /v1/documents/{id}/text` — extracted page text. View-gated, stateless.
#[utoipa::path(
    get, path = "/v1/documents/{id}/text", tag = "documents",
    params(
        ("id" = Uuid, Path, description = "Document id"),
        ("pages" = Option<String>, Query, description = "Comma-separated 1-based page numbers (default: all)"),
    ),
    responses(
        (status = 200, description = "Extracted text"),
        (status = 404, description = "Document not viewable"),
    ),
)]
pub async fn document_text(
    State(st): State<AppState>,
    session: tower_sessions::Session,
    Path(id): Path<Uuid>,
    Query(q): Query<TextQuery>,
) -> Result<axum::Json<serde_json::Value>> {
    let user = require_user(&session).await?;
    let (bytes, _version) = load_viewable(&st, &user, id).await?;
    let pages: Option<Vec<u64>> = q.pages.as_deref().map(|s| {
        s.split(',').filter_map(|p| p.trim().parse::<u64>().ok()).collect()
    });
    let text = st
        .render_pool
        .run(move || DocCtx::open(&bytes).and_then(|c| c.text(pages).map_err(|e| format!("{e:?}"))))
        .await
        .map_err(|e| AppError::Internal(anyhow::anyhow!("text pool: {e}")))?
        .map_err(|_| AppError::Internal(anyhow::anyhow!("stored document failed to parse")))?;
    Ok(axum::Json(text))
}

#[cfg(test)]
mod tests {
    #[test]
    fn dpi_is_clamped() {
        let bounded = |d: Option<f64>| d.unwrap_or(super::DEFAULT_DPI).clamp(super::MIN_DPI, super::MAX_DPI);
        assert!(bounded(Some(5000.0)) <= super::MAX_DPI);
        assert!(bounded(Some(1.0)) >= super::MIN_DPI);
        assert_eq!(bounded(None), super::DEFAULT_DPI);
    }
}
