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
mod secrets;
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

    // OCR is offered whenever the engine has a usable reader — the bundled
    // tesseract binary (the default self-host path) or ocrs models an operator
    // provisioned via PDFCRAFT_MODELS. We confirm one actually loads, so a broken
    // install leaves OCR off rather than failing per use (honest state).
    let ocr_engine = commands::DocCtx::new_blank().ok().and_then(|c| c.ocr_engine());
    match &ocr_engine {
        Some(e) => tracing::info!("OCR enabled (engine: {e})"),
        None => tracing::info!(
            "OCR disabled: no usable engine. Install tesseract-ocr, or point PDFCRAFT_MODELS at ocrs models"
        ),
    }

    // Signing-key custody (ADR 0004): the envelope-encryption vault is built from a
    // base64 master key. Unset → signing is off (enrolment refused), honest state.
    let signing_vault = match std::env::var("SIGNING_MASTER_KEY").ok().filter(|s| !s.is_empty()) {
        Some(k) => {
            let wrapper = secrets::EnvKeyWrapper::from_base64(&k)
                .context("SIGNING_MASTER_KEY is invalid")?;
            tracing::info!("signing custody enabled (env master key)");
            Some(std::sync::Arc::new(secrets::Vault::new(Box::new(wrapper))))
        }
        None => {
            tracing::info!("signing disabled: set SIGNING_MASTER_KEY (base64, 32 bytes) to enable it");
            None
        }
    };

    let sessions = routes::session_layer(&pool, cfg.secure_cookies).await?;
    let app = routes::router(pool, store, sessions, &cfg.web_dist, id0, ocr_engine, signing_vault);

    let listener = tokio::net::TcpListener::bind(&cfg.bind_addr)
        .await
        .with_context(|| format!("binding {}", cfg.bind_addr))?;
    tracing::info!("pdf0-server listening on http://{}", cfg.bind_addr);

    axum::serve(listener, app).await.context("server error")?;
    Ok(())
}
