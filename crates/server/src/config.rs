//! Process configuration, entirely from the environment (12-factor; Docker-friendly).

/// Server configuration.
pub struct Config {
    /// Postgres connection string. MUST point at the NOSUPERUSER app role so RLS
    /// is enforced (a superuser connection silently bypasses row-level security).
    pub database_url: String,
    /// Address to bind the HTTP server to.
    pub bind_addr: String,
    /// Postgres connection-pool size.
    pub max_connections: u32,
    /// Mark the session cookie `Secure` (set in production behind HTTPS).
    pub secure_cookies: bool,
    /// Directory holding the built SPA (`web/dist`), served under `/app`. When it
    /// does not exist (e.g. the frontend hasn't been built), `/app` simply 404s.
    pub web_dist: String,
    /// When set, pdf0 also accepts an id0-issued session token (0-contrib
    /// `docs/platform-identity-and-shell.md`). Unset (the default) → pdf0 runs its
    /// own password login exactly as before; this is purely additive.
    pub id0: Option<Id0Config>,
    /// Where rendition bytes live. Default: Postgres (pdf0's original turnkey
    /// behaviour); set `BLOB_BACKEND` to move bytes out of the database.
    pub blob: BlobConfig,
    /// Base URL of file0, the suite document service (`FILE0_URL`, e.g.
    /// `http://acme-file0:8100`). When set, pdf0 can run the `doc.render` capability
    /// over a file0-stored document; unset → the capability is unavailable.
    pub file0: Option<String>,
}

/// The blob backend for rendition bytes. Metadata is always Postgres under RLS;
/// this chooses only where the *bytes* live. Selected by `BLOB_BACKEND`:
/// `pg` (default) · `fs` · `s3` · `webdav`. The shared content plane's
/// `OpenDalBlobStore` carries fs/S3/WebDAV; `PgBlobStore` the Postgres path.
///
/// NOTE: when several suite apps share one content plane, they MUST all point at
/// the same backend/bucket, or a rendition written by one is unreadable by another.
pub enum BlobConfig {
    /// Bytes in Postgres (`blobs` table, under RLS). Turnkey; bloats the DB at scale.
    Postgres,
    /// Local filesystem via OpenDAL `fs` — the turnkey self-host choice.
    /// `BLOB_FS_ROOT` sets the directory (default `./data/blobs`).
    Fs { root: String },
    /// S3-compatible object storage via OpenDAL. Credentials left unset fall back
    /// to OpenDAL's environment / instance-role chain. `BLOB_S3_*` env vars.
    S3 {
        bucket: String,
        region: Option<String>,
        endpoint: Option<String>,
        access_key_id: Option<String>,
        secret_access_key: Option<String>,
        root: Option<String>,
    },
    /// A WebDAV server via OpenDAL. `BLOB_WEBDAV_*` env vars.
    WebDav {
        endpoint: String,
        username: Option<String>,
        password: Option<String>,
        root: Option<String>,
    },
}

impl BlobConfig {
    fn from_env() -> anyhow::Result<Self> {
        fn opt(k: &str) -> Option<String> {
            std::env::var(k).ok().filter(|s| !s.is_empty())
        }
        Ok(match opt("BLOB_BACKEND").as_deref() {
            None | Some("pg") | Some("postgres") => BlobConfig::Postgres,
            Some("fs") => BlobConfig::Fs {
                root: opt("BLOB_FS_ROOT").unwrap_or_else(|| "./data/blobs".to_string()),
            },
            Some("s3") => BlobConfig::S3 {
                bucket: opt("BLOB_S3_BUCKET")
                    .ok_or_else(|| anyhow::anyhow!("BLOB_BACKEND=s3 requires BLOB_S3_BUCKET"))?,
                region: opt("BLOB_S3_REGION"),
                endpoint: opt("BLOB_S3_ENDPOINT"),
                access_key_id: opt("BLOB_S3_ACCESS_KEY_ID"),
                secret_access_key: opt("BLOB_S3_SECRET_ACCESS_KEY"),
                root: opt("BLOB_S3_ROOT"),
            },
            Some("webdav") => BlobConfig::WebDav {
                endpoint: opt("BLOB_WEBDAV_ENDPOINT").ok_or_else(|| {
                    anyhow::anyhow!("BLOB_BACKEND=webdav requires BLOB_WEBDAV_ENDPOINT")
                })?,
                username: opt("BLOB_WEBDAV_USERNAME"),
                password: opt("BLOB_WEBDAV_PASSWORD"),
                root: opt("BLOB_WEBDAV_ROOT"),
            },
            Some(other) => {
                anyhow::bail!("unknown BLOB_BACKEND {other:?} (expected pg|fs|s3|webdav)")
            }
        })
    }
}
// OCR engine selection is read from the engine at startup, not from config: the
// image bundles tesseract (Apache-2.0), and an operator may add the in-process
// `ocrs` engine by pointing the engine's own `PDFCRAFT_MODELS` at its models
// (pdf0 ships none — they are CC-BY-SA, off our licence allow-list). pdf0 does not
// read that variable itself; it detects whichever engine loaded (see main.rs,
// DocCtx::ocr_engine) and reports it via /v1/capabilities.

/// Settings for accepting identity-provider (Keycloak) tokens. Enabled by providing
/// the provider's JWKS — either a URL to fetch at startup (`ID0_JWKS_URL`, e.g.
/// `{keycloak}/realms/forkable/protocol/openid-connect/certs`) or the JSON inline
/// (`ID0_JWKS_JSON`). The URL is preferred: no paste, and it tracks key material.
pub struct Id0Config {
    /// The JWKS as JSON, if configured inline.
    pub jwks_json: Option<String>,
    /// The JWKS URL to fetch at startup, if configured.
    pub jwks_url: Option<String>,
    /// The `iss` claim pdf0 requires.
    pub issuer: String,
    /// The `aud` claim pdf0 requires.
    pub audience: String,
}

impl Config {
    pub fn from_env() -> anyhow::Result<Self> {
        Ok(Self {
            database_url: std::env::var("DATABASE_URL")
                .map_err(|_| anyhow::anyhow!("DATABASE_URL must be set"))?,
            bind_addr: std::env::var("BIND_ADDR").unwrap_or_else(|_| "127.0.0.1:8099".to_string()),
            max_connections: std::env::var("MAX_CONNECTIONS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(5),
            secure_cookies: std::env::var("SECURE_COOKIES")
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
                .unwrap_or(false),
            web_dist: std::env::var("WEB_DIST").unwrap_or_else(|_| "web/dist".to_string()),
            blob: BlobConfig::from_env()?,
            file0: std::env::var("FILE0_URL").ok().filter(|s| !s.is_empty()),
            id0: {
                let jwks_json = std::env::var("ID0_JWKS_JSON").ok().filter(|s| !s.is_empty());
                let jwks_url = std::env::var("ID0_JWKS_URL").ok().filter(|s| !s.is_empty());
                (jwks_json.is_some() || jwks_url.is_some()).then(|| Id0Config {
                    jwks_json,
                    jwks_url,
                    issuer: std::env::var("ID0_ISSUER").unwrap_or_else(|_| "id0".to_string()),
                    audience: std::env::var("ID0_AUDIENCE").unwrap_or_else(|_| "0-suite".to_string()),
                })
            },
        })
    }
}
