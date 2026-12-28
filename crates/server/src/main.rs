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
mod file0;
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

    // The shared content plane (0-libs `zero-docstore`) backs document storage.
    // Metadata is always Postgres under RLS; the blob backend for the bytes is
    // chosen by `BLOB_BACKEND` (pg default · fs · s3 · webdav). Several suite apps
    // sharing one plane must agree on the backend (see `config::BlobConfig`).
    let blobs: std::sync::Arc<dyn zero_docstore::BlobStore> = match &cfg.blob {
        config::BlobConfig::Postgres => {
            tracing::info!("blob storage: Postgres (turnkey; bytes in the database)");
            std::sync::Arc::new(zero_docstore::PgBlobStore::new(pool.clone()))
        }
        config::BlobConfig::Fs { root } => {
            std::fs::create_dir_all(root)
                .with_context(|| format!("creating blob directory {root}"))?;
            let op = opendal::Operator::new(opendal::services::Fs::default().root(root))
                .context("building the filesystem blob store")?;
            tracing::info!("blob storage: filesystem at {root}");
            std::sync::Arc::new(zero_docstore::OpenDalBlobStore::new(op))
        }
        config::BlobConfig::S3 {
            bucket,
            region,
            endpoint,
            access_key_id,
            secret_access_key,
            root,
        } => {
            let mut b = opendal::services::S3::default().bucket(bucket);
            if let Some(r) = region {
                b = b.region(r);
            }
            if let Some(e) = endpoint {
                b = b.endpoint(e);
            }
            if let (Some(k), Some(s)) = (access_key_id, secret_access_key) {
                b = b.access_key_id(k).secret_access_key(s);
            }
            if let Some(p) = root {
                b = b.root(p);
            }
            let op = opendal::Operator::new(b).context("building the S3 blob store")?;
            tracing::info!("blob storage: S3 bucket {bucket}");
            std::sync::Arc::new(zero_docstore::OpenDalBlobStore::new(op))
        }
        config::BlobConfig::WebDav {
            endpoint,
            username,
            password,
            root,
        } => {
            let mut b = opendal::services::Webdav::default().endpoint(endpoint);
            if let Some(u) = username {
                b = b.username(u);
            }
            if let Some(pw) = password {
                b = b.password(pw);
            }
            if let Some(p) = root {
                b = b.root(p);
            }
            let op = opendal::Operator::new(b).context("building the WebDAV blob store")?;
            tracing::info!("blob storage: WebDAV at {endpoint}");
            std::sync::Arc::new(zero_docstore::OpenDalBlobStore::new(op))
        }
    };
    let docstore = zero_docstore::DocStore::new(pool.clone(), blobs);
    let store: std::sync::Arc<dyn store::DocumentStore> =
        std::sync::Arc::new(store::docstore::SharedStore::new(docstore.clone()));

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

    // Optional file0 client: when FILE0_URL is set, pdf0 can run the doc.render
    // capability over a document that lives in file0 (the suite document service).
    let file0 = match cfg.file0.as_ref() {
        Some(url) => {
            tracing::info!("file0 client enabled: doc.render available over {url}");
            Some(std::sync::Arc::new(file0::Client::new(url.clone())))
        }
        None => {
            tracing::info!("file0 client disabled (FILE0_URL unset): doc.render unavailable");
            None
        }
    };

    let sessions = routes::session_layer(&pool, cfg.secure_cookies).await?;
    let app = routes::router(
        pool,
        store,
        docstore,
        sessions,
        &cfg.web_dist,
        routes::Integrations {
            id0,
            ocr_engine,
            file0,
        },
    );

    let listener = tokio::net::TcpListener::bind(&cfg.bind_addr)
        .await
        .with_context(|| format!("binding {}", cfg.bind_addr))?;
    tracing::info!("pdf0-server listening on http://{}", cfg.bind_addr);

    axum::serve(listener, app).await.context("server error")?;
    Ok(())
}
