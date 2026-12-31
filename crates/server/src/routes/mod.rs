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

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    /// Cache of rendered page PNGs, keyed by (document, page, version, scale), so a
    /// page is rasterised once and served to every viewer until the document changes.
    pub render_cache: crate::render_cache::RenderCache,
    /// Bounded executor for page renders: runs them off the async workers and caps
    /// how many execute at once, so a burst degrades gracefully instead of
    /// oversubscribing the CPU.
    pub render_pool: crate::render_pool::RenderPool,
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

/// Inject the suite monitor-widget config into the served index.html, if configured.
/// When TYPE0_WIDGET_URL + TYPE0_WIDGET_CHANNEL are set, emit a window.__TYPE0_WIDGET__
/// global that the shared kit's autoMountSupportWidget (@forkable-co/ui) reads to load
/// type0's widget with telemetry. Unset => unchanged. Values are operator-set env.
fn inject_suite_widget(html: String) -> String {
    let (Ok(url), Ok(channel)) = (
        std::env::var("TYPE0_WIDGET_URL"),
        std::env::var("TYPE0_WIDGET_CHANNEL"),
    ) else {
        return html;
    };
    if url.is_empty() || channel.is_empty() {
        return html;
    }
    let telemetry = std::env::var("TYPE0_WIDGET_TELEMETRY")
        .map(|v| v != "false" && v != "0")
        .unwrap_or(true);
    let cfg = serde_json::json!({ "baseUrl": url, "channelToken": channel, "telemetry": telemetry });
    let snippet = format!("<script>window.__TYPE0_WIDGET__={cfg};</script>");
    match html.rfind("</head>") {
        Some(i) => { let mut s = html; s.insert_str(i, &snippet); s }
        None => format!("{snippet}{html}"),
    }
}

pub fn router(
    pool: PgPool,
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
        pool,
        render_cache: crate::render_cache::RenderCache::new(RENDER_CACHE_BYTES),
        render_pool: crate::render_pool::RenderPool::new(crate::render_pool::default_concurrency()),
        id0,
        ocr_engine,
        file0,
    };

    // The built SPA under /app: real files in /app/assets/* are served from disk;
    // any other /app path (the SPA's own client-side routes) serves index.html
    // with 200 so the app boots and routes client-side. index.html is read once at
    // startup; if the frontend isn't built it is absent and /app paths 404,
    // leaving the API unaffected.
    let i18n_dir = std::env::var("I18N_DIR").unwrap_or_else(|_| format!("{web_dist}/i18n"));
        let index_html =
        std::fs::read_to_string(format!("{web_dist}/index.html")).ok().map(inject_suite_widget).map(inject_suite_locales)
        .map(|h| inject_suite_locales_index(h, &i18n_dir));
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
        // The live edit lock: a single editor holds a file0 PDF while editing it in
        // place; the client heartbeats (POST) and releases (DELETE).
        .route(
            "/v1/file0/documents/{id}/lock",
            post(crate::file0::lock).delete(crate::file0::unlock),
        )
        .nest_service("/app/i18n", ServeDir::new(&i18n_dir))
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


/// Inject the install's enabled-locales allowlist into the served index.html.
///
/// `SUITE_LOCALES` (comma-separated locale codes, operator-set env) emits a
/// `window.__SUITE_LOCALES__` global that the i18n runtime reads to restrict the
/// language picker to exactly the locales this install enables. Unset or empty =>
/// returned unchanged (the app offers every embedded locale). English is always
/// available regardless. Values are operator-set env, not user input.
/// Inject the central-serving locale index into the served index.html.
///
/// Central serving does not bake catalogs into the image: an init-container (the
/// 0-i18n catalog image) writes the enabled locales to the I18N_DIR volume, whose
/// `locales.json` ([{locale,name}]) we serve at <base>/i18n and also inject here as
/// `window.__SUITE_LOCALES_INDEX__` so the runtime can build the picker before any
/// catalog fetch. Absent (an embedded/standalone build) => returned unchanged and
/// the SPA uses its bundled index. The file is operator-provisioned, not user input.
fn inject_suite_locales_index(html: String, i18n_dir: &str) -> String {
    let Ok(raw) = std::fs::read_to_string(format!("{i18n_dir}/locales.json")) else {
        return html;
    };
    let raw = raw.trim();
    if raw.is_empty() || raw == "[]" {
        return html;
    }
    let snippet = format!("<script>window.__SUITE_LOCALES_INDEX__={raw};</script>");
    match html.rfind("</head>") {
        Some(i) => {
            let mut s = html;
            s.insert_str(i, &snippet);
            s
        }
        None => format!("{snippet}{html}"),
    }
}

fn inject_suite_locales(html: String) -> String {
    let Ok(raw) = std::env::var("SUITE_LOCALES") else {
        return html;
    };
    let locales: Vec<String> = raw
        .split(',')
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    if locales.is_empty() {
        return html;
    }
    let snippet = format!(
        "<script>window.__SUITE_LOCALES__={};</script>",
        serde_json::json!(locales)
    );
    match html.rfind("</head>") {
        Some(i) => {
            let mut s = html;
            s.insert_str(i, &snippet);
            s
        }
        None => format!("{snippet}{html}"),
    }
}
