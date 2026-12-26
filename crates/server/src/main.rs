//! pdf0 backend — PdfCraft's PDF engine on the forkable platform.
//!
//! Axum + Postgres with row-level-security tenant isolation (`zero-tenant`),
//! session auth (`zero-auth`), the shared error contract (`zero-http`), a
//! documents resource with per-document sharing (`zero-authz`), the engine's
//! headless command catalogue (`zero-command` over `pdfcraft-automation`), and
//! server-side page rendering.
//!
//! `pdf0-server openapi` prints the OpenAPI 3.1 document to stdout and exits (no
//! database needed), so CI and the client generator can snapshot the contract.
//! `pdf0-server probe` dumps the engine's tool catalogue (a dev aid).
#![forbid(unsafe_code)]

mod auth;
mod authz;
mod commands;
mod config;
mod error;
mod format;
mod id0;
mod openapi;
mod probe;
mod render_cache;
mod render_pool;
mod routes;
mod store;

use anyhow::Context;
use sqlx::postgres::PgPoolOptions;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    match std::env::args().nth(1).as_deref() {
        Some("openapi") => {
            use utoipa::OpenApi;
            let doc = openapi::ApiDoc::openapi()
                .to_pretty_json()
                .context("serializing OpenAPI document")?;
            println!("{doc}");
            return Ok(());
        }
        Some("probe") => return probe::run(),
        _ => {}
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let cfg = config::Config::from_env()?;

    let pool = PgPoolOptions::new()
        .max_connections(cfg.max_connections)
        .connect(&cfg.database_url)
        .await
        .context("connecting to Postgres")?;

    sqlx::migrate!("./migrations")
        .run(&pool)
        .await
        .context("running migrations")?;

    let store: std::sync::Arc<dyn store::DocumentStore> =
        std::sync::Arc::new(store::pg::PgStore::new(pool.clone()));

    // Optional id0 client path: when id0's JWKS is configured, pdf0 also accepts
    // id0 bearer tokens. Default: off, password login only.
    let id0 = match cfg.id0.as_ref() {
        Some(c) => {
            tracing::info!(
                "id0 client enabled: accepting id0 bearer tokens (issuer {}, audience {})",
                c.issuer,
                c.audience
            );
            Some(std::sync::Arc::new(id0::Verifier::from_config(c).await?))
        }
        None => {
            tracing::info!(
                "id0 client disabled (neither ID0_JWKS_URL nor ID0_JWKS_JSON set): password login only"
            );
            None
        }
    };

    // OCR is a feature flag: the engine reads its models from PDFCRAFT_MODELS, so
    // that variable's presence turns OCR on. We only offer it when a model actually
    // loads (so a misconfigured path leaves OCR off rather than failing per use).
    let ocr_enabled = cfg.ocr_models.is_some()
        && commands::DocCtx::new_blank().map(|c| c.ocr_available()).unwrap_or(false);
    match (&cfg.ocr_models, ocr_enabled) {
        (Some(d), true) => tracing::info!("OCR enabled: models at {d}"),
        (Some(d), false) => {
            tracing::warn!("OCR disabled: PDFCRAFT_MODELS={d} but no usable OCR engine loaded there")
        }
        (None, _) => tracing::info!(
            "OCR disabled: set PDFCRAFT_MODELS to a folder of ocrs models to enable it"
        ),
    }

    let sessions = routes::session_layer(&pool, cfg.secure_cookies).await?;
    let app = routes::router(pool, store, sessions, &cfg.web_dist, id0, ocr_enabled);

    let listener = tokio::net::TcpListener::bind(&cfg.bind_addr)
        .await
        .with_context(|| format!("binding {}", cfg.bind_addr))?;
    tracing::info!("pdf0-server listening on http://{}", cfg.bind_addr);

    axum::serve(listener, app).await.context("server error")?;
    Ok(())
}
