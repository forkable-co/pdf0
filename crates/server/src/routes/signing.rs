//! `/v1/signing-identities` — the tenant's signing identities (ADR 0004).
//!
//! Enrolling or listing an identity is gated on the ReBAC **signing** capability:
//! `manage` on the per-tenant `signing` object (held by a `signing-admin`, seeded to
//! the org's first user at signup). The private key + password are **envelope-
//! encrypted** before storage (never in the clear); RLS scopes rows to the tenant.
//!
//! This slice covers enrolment and listing. Using an identity to *sign* a document
//! (gated on `sign`) and granting the `signer`/`signing-admin` roles to other users
//! are later slices.

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::HeaderMap;
use serde::Serialize;
use uuid::Uuid;
use zero_authz::ObjectRef;

use crate::auth::require_user;
use crate::authz;
use crate::error::{AppError, Result};
use crate::routes::AppState;
use crate::secrets::Vault;

/// A stored signing identity, as returned to the UI (metadata only — never the key).
#[derive(Serialize, utoipa::ToSchema)]
pub struct SigningIdentity {
    id: Uuid,
    label: String,
    /// Certificate subject (who the signature is from).
    subject: String,
    /// Certificate issuer (the CA; equals the subject when self-signed).
    issuer: String,
    /// Self-signed certificates are for internal/testing only — not externally
    /// trusted. The UI should flag this.
    self_signed: bool,
    valid_from: Option<String>,
    valid_to: Option<String>,
}

/// The sealed payload: the PKCS#12 bytes and the password needed to open them. JSON
/// so it is self-describing inside the ciphertext; base64 for the binary key.
#[derive(serde::Serialize, serde::Deserialize)]
struct SealedIdentity {
    p12_b64: String,
    password: String,
}

/// The tenant's signing capability object (a per-tenant singleton: id = tenant id).
fn signing_object(tenant: Uuid) -> ObjectRef {
    ObjectRef::new(authz::SIGNING, tenant)
}

/// Require that `signing` is configured on this deployment and the caller holds the
/// given permission on the tenant's signing object.
async fn require_signing(
    st: &AppState,
    user: &zero_auth::CurrentUser,
    perm: &str,
) -> Result<std::sync::Arc<Vault>> {
    let vault = st
        .signing_vault
        .clone()
        .ok_or(AppError::BadRequest("signing is not configured on this server"))?;
    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    let engine = authz::engine_for(&st.authz, &mut tx, user.tenant_id).await?;
    let ok = engine.check(user.tenant_id, user.user_id, perm, &signing_object(user.tenant_id));
    tx.commit().await?;
    if !ok {
        return Err(AppError::Forbidden);
    }
    Ok(vault)
}

/// `POST /v1/signing-identities` — enrol a PKCS#12 (`.p12`/`.pfx`) signing identity.
/// Body: the raw `.p12` bytes. Headers: `x-p12-password` (the file's password) and
/// optional `x-label`. Gated on `manage` of the signing object.
#[utoipa::path(
    post, path = "/v1/signing-identities", tag = "signing",
    request_body(content = Vec<u8>, description = "Raw PKCS#12 (.p12/.pfx) bytes", content_type = "application/octet-stream"),
    params(
        ("x-p12-password" = String, Header, description = "Password for the PKCS#12 file"),
        ("x-label" = Option<String>, Header, description = "A label for this identity"),
    ),
    responses(
        (status = 200, description = "Identity enrolled (metadata only)", body = SigningIdentity),
        (status = 400, description = "Signing not configured, or the file/password is invalid"),
        (status = 403, description = "Caller is not a signing-admin"),
        (status = 401, description = "No active session"),
    ),
)]
pub async fn enrol(
    State(st): State<AppState>,
    session: tower_sessions::Session,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<SigningIdentity>> {
    let user = require_user(&session).await?;
    let vault = require_signing(&st, &user, authz::MANAGE).await?;

    if body.is_empty() {
        return Err(AppError::BadRequest("a PKCS#12 body is required"));
    }
    let password = header_str(&headers, "x-p12-password").unwrap_or_default();
    let label = header_str(&headers, "x-label").unwrap_or_else(|| "Signing identity".to_string());

    // Validate the file + password by opening it with the engine, and read the
    // certificate metadata. We do not keep the parsed key beyond this.
    let id = pdfcraft_engine::sign::pkcs12::open(&body, &password)
        .map_err(|_| AppError::BadRequest("the PKCS#12 file could not be opened (wrong password or malformed)"))?;
    let cert = &id.certificate;
    let subject = cert.subject.display();
    let issuer = cert.issuer.display();
    let self_signed = cert.is_self_signed();
    let valid_from = Some(cert.not_before.to_string());
    let valid_to = Some(cert.not_after.to_string());

    // Seal the key + password, and confirm it opens back before storing (integrity).
    let payload = serde_json::to_vec(&SealedIdentity {
        p12_b64: base64_encode(&body),
        password,
    })
    .map_err(|e| AppError::Internal(anyhow::anyhow!("seal encode: {e}")))?;
    let sealed = vault
        .seal(&payload)
        .map_err(|e| AppError::Internal(anyhow::anyhow!("seal: {e}")))?;
    let roundtrip = vault
        .open(&sealed)
        .map_err(|e| AppError::Internal(anyhow::anyhow!("seal verify: {e}")))?;
    if roundtrip[..] != payload[..] {
        return Err(AppError::Internal(anyhow::anyhow!("seal round-trip mismatch")));
    }

    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    let new_id: Uuid = sqlx::query_scalar(
        "insert into signing_identities \
         (tenant_id, label, subject, issuer, self_signed, valid_from, valid_to, wrapped_key, ciphertext) \
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9) returning id",
    )
    .bind(user.tenant_id)
    .bind(&label)
    .bind(&subject)
    .bind(&issuer)
    .bind(self_signed)
    .bind(&valid_from)
    .bind(&valid_to)
    .bind(&sealed.wrapped_key)
    .bind(&sealed.ciphertext)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;

    Ok(Json(SigningIdentity { id: new_id, label, subject, issuer, self_signed, valid_from, valid_to }))
}

/// `GET /v1/signing-identities` — list the tenant's signing identities (metadata
/// only). Gated on `sign` (a signer or admin may see what they can sign with).
#[utoipa::path(
    get, path = "/v1/signing-identities", tag = "signing",
    responses(
        (status = 200, description = "The tenant's signing identities", body = [SigningIdentity]),
        (status = 403, description = "Caller has no signing role"),
        (status = 401, description = "No active session"),
    ),
)]
pub async fn list(
    State(st): State<AppState>,
    session: tower_sessions::Session,
) -> Result<Json<Vec<SigningIdentity>>> {
    let user = require_user(&session).await?;
    require_signing(&st, &user, authz::SIGN).await?;

    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    let rows = sqlx::query_as::<_, (Uuid, String, String, String, bool, Option<String>, Option<String>)>(
        "select id, label, subject, issuer, self_signed, valid_from, valid_to \
         from signing_identities order by created_at",
    )
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;

    Ok(Json(
        rows.into_iter()
            .map(|(id, label, subject, issuer, self_signed, valid_from, valid_to)| SigningIdentity {
                id,
                label,
                subject,
                issuer,
                self_signed,
                valid_from,
                valid_to,
            })
            .collect(),
    ))
}

fn header_str(headers: &HeaderMap, name: &str) -> Option<String> {
    headers.get(name).and_then(|v| v.to_str().ok()).map(str::to_string).filter(|s| !s.is_empty())
}

fn base64_encode(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}
