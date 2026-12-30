//! HTTP routes.
//!
//! `/v1/auth/*` is session-based authentication. `/v1/convert` is the stateless
//! engine proof (no DB, no auth). `/v1/documents` is the tenant-scoped resource:
//! the active tenant comes from the caller's session, and every DB access goes
//! through `zero_tenant::begin_tenant` so row-level security scopes it.

pub(crate) mod capabilities;
pub(crate) mod commands;
pub(crate) mod convert;
pub(crate) mod documents;
pub(crate) mod pages;

use anyhow::Context;
use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Redirect};
use axum::routing::{get, post};
use sqlx::PgPool;
use tower_http::services::ServeDir;
use tower_sessions::{ExpiredDeletion, SessionManagerLayer};
use tower_sessions_sqlx_store::PostgresStore;

const MAX_UPLOAD_BYTES: usize = 32 * 1024 * 1024;

/// Byte cap for the rendered-page cache. ~256 MiB holds a few thousand page
/// PNGs; FIFO eviction past it only costs a re-render.
const RENDER_CACHE_BYTES: usize = 256 * 1024 * 1024;

/// How long a tenant's built permission engine is reused before it is reloaded
/// from Postgres. Short: a grant change invalidates the cache explicitly, so this
/// is only a backstop (bounding how stale a check can be if an invalidation is
/// ever missed).
const AUTHZ_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(5);

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    /// The document backing store (ADR 0001), now the shared content plane
    /// adapter over [`zero_docstore`]. Covers the read/edit paths.
    pub store: std::sync::Arc<dyn crate::store::DocumentStore>,
    /// The content plane itself, for paths that compose a write with the app's own
    /// writes in one transaction — document creation (document + rendition + owner
    /// grant, atomic). Read/edit paths use `store`.
    pub docstore: zero_docstore::DocStore,
    /// Cache of rendered page PNGs, keyed by (document, page, version, scale), so a
    /// page is rasterised once and served to every viewer until the document changes.
    pub render_cache: crate::render_cache::RenderCache,
    /// Bounded executor for page renders: runs them off the async workers and caps
    /// how many execute at once, so a burst degrades gracefully instead of
    /// oversubscribing the CPU.
    pub render_pool: crate::render_pool::RenderPool,
    /// Short-lived per-tenant cache of built permission engines.
    pub authz: crate::authz::AuthzCache,
    /// When set, pdf0 also accepts id0-issued bearer tokens (validated against the
    /// provider's JWKS). `None` → password login only.
    pub id0: Option<std::sync::Arc<crate::id0::Verifier>>,
    /// The OCR engine this deployment will use (`ocrs` or `tesseract`), or `None`
    /// when OCR is unavailable. Reported by `/v1/capabilities` so the UI offers OCR
    /// only when it works and names the right engine on `ocr_recognize`.
    pub ocr_engine: Option<String>,
    /// Client for file0, the suite document service. When set, the `doc.render`
    /// capability can run over a file0-stored document. `None` → FILE0_URL unset.
    pub file0: Option<std::sync::Arc<crate::file0::Client>>,
}

/// Build the session-manager layer over a Postgres-backed store.
///
/// Sessions live in Postgres (its own `tower_sessions.session` table, created
/// here), so a login survives a restart and is shared across replicas. The table
/// holds only session id → payload (no tenant data), so it needs no RLS.
pub async fn session_layer(
    pool: &PgPool,
    secure_cookies: bool,
) -> anyhow::Result<SessionManagerLayer<PostgresStore>> {
    let store = PostgresStore::new(pool.clone());
    store.migrate().await.context("creating the session store table")?;

    // Sweep expired sessions so the table doesn't grow without bound. One
    // best-effort background loop per process; the delete is idempotent.
    let reaper = store.clone();
    tokio::spawn(async move {
        if let Err(e) = reaper
            .continuously_delete_expired(tokio::time::Duration::from_secs(600))
            .await
        {
            tracing::warn!("session store expiry sweep stopped: {e}");
        }
    });

    Ok(SessionManagerLayer::new(store).with_secure(secure_cookies))
}

/// Optional integrations wired into the router, each off by default: id0 token
/// acceptance, the detected OCR engine, and the file0 document-service client.
pub struct Integrations {
    pub id0: Option<std::sync::Arc<crate::id0::Verifier>>,
    pub ocr_engine: Option<String>,
    pub file0: Option<std::sync::Arc<crate::file0::Client>>,
}

pub fn router(
    pool: PgPool,
    store: std::sync::Arc<dyn crate::store::DocumentStore>,
    docstore: zero_docstore::DocStore,
    sessions: SessionManagerLayer<PostgresStore>,
    web_dist: &str,
    integrations: Integrations,
) -> Router {
    let Integrations {
        id0,
        ocr_engine,
        file0,
    } = integrations;
    let state = AppState {
        store,
        docstore,
        pool,
        render_cache: crate::render_cache::RenderCache::new(RENDER_CACHE_BYTES),
        render_pool: crate::render_pool::RenderPool::new(crate::render_pool::default_concurrency()),
        authz: crate::authz::AuthzCache::new(AUTHZ_CACHE_TTL),
        id0,
        ocr_engine,
        file0,
    };

    // The built SPA under /app: real files in /app/assets/* are served from disk;
    // any other /app path (the SPA's own client-side routes) serves index.html
    // with 200 so the app boots and routes client-side. index.html is read once at
    // startup; if the frontend isn't built it is absent and /app paths 404,
    // leaving the API unaffected.
    let index_html = std::fs::read_to_string(format!("{web_dist}/index.html")).ok();
    let spa_fallback = move |uri: axum::http::Uri| {
        let html = index_html.clone();
        async move {
            match html {
                Some(h) if uri.path().starts_with("/app") => Html(h).into_response(),
                _ => StatusCode::NOT_FOUND.into_response(),
            }
        }
    };

    Router::new()
        .route("/health", get(|| async { "ok" }))
        .route("/", get(|| async { Redirect::temporary("/app/") }))
        .nest_service(
            "/app/assets",
            ServeDir::new(format!("{web_dist}/assets"))
                .precompressed_br()
                .precompressed_gzip(),
        )
        .route("/v1/auth/signup", post(crate::auth::signup))
        .route("/v1/auth/login", post(crate::auth::login))
        .route("/v1/auth/logout", post(crate::auth::logout))
        .route("/v1/auth/me", get(crate::auth::me))
        .route("/v1/suite", get(crate::id0::suite))
        .route("/enter", get(crate::id0::enter))
        .route("/v1/convert", post(convert::convert))
        .route("/v1/openapi.json", get(crate::openapi::openapi_json))
        .route("/v1/capabilities", get(capabilities::capabilities))
        .route("/v1/documents", post(documents::create).get(documents::list))
        .route("/v1/documents/import", post(documents::import))
        .route("/v1/documents/{id}", get(documents::get_one))
        .route("/v1/documents/{id}/raw", get(documents::get_raw))
        .route("/v1/documents/{id}/download", get(documents::get_download))
        .route("/v1/documents/{id}/compare", post(documents::compare))
        .route("/v1/documents/{id}/compare/upload", post(documents::compare_upload))
        .route("/v1/documents/{id}/pages", get(pages::page_info))
        .route("/v1/documents/{id}/pages/{page}", get(pages::page_png))
        .route("/v1/documents/{id}/inspect", get(pages::document_inspect))
        .route("/v1/documents/{id}/text", get(pages::document_text))
        .route(
            "/v1/documents/{id}/grants",
            post(documents::add_grant).delete(documents::remove_grant),
        )
        .route("/v1/commands", get(commands::list_commands))
        .route("/v1/documents/{id}/commands", post(commands::run_command))
        // Cross-app content plane: the shared file0 library, and rendering a
        // file0-stored document to a `pdf` rendition written back onto the same
        // file0 document (doc.render).
        .route("/v1/file0/documents", get(crate::file0::library))
        .route("/v1/file0/documents/{id}/pages", get(crate::file0::pages))
        .route(
            "/v1/file0/documents/{id}/pages/{page}",
            get(crate::file0::page_png),
        )
        .route(
            "/v1/file0/documents/{id}/render",
            post(crate::file0::render),
        )
        // 1d: open a file0 document in the full editor (import a working copy from
        // file0), and save the edited result back onto it as a `pdf` rendition.
        .route("/v1/file0/documents/{id}/open", post(crate::file0::open))
        .route(
            "/v1/file0/documents/{id}/from/{working}",
            post(crate::file0::save),
        )
        // The live edit lock: a single editor holds a file0 PDF while editing it in
        // place, autosaving back; the client heartbeats (POST) and releases (DELETE).
        .route(
            "/v1/file0/documents/{id}/lock",
            post(crate::file0::lock).delete(crate::file0::unlock),
        )
        .fallback(spa_fallback)
        .layer(DefaultBodyLimit::max(MAX_UPLOAD_BYTES))
        // Runs inside the session layer (so `Session` is available): when id0 is
        // enabled, a valid id0 bearer token establishes the session.
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            crate::id0::bearer_auth,
        ))
        .layer(sessions)
        .with_state(state)
}
