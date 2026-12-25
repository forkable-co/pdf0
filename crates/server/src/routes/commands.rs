//! HTTP surface for the document-command registry (`crate::commands`).
//!
//! `GET /v1/commands` lists the server-level catalogue (for UIs and agents to
//! introspect); the engine's full per-document tool catalogue is `engine.commands`.
//! `POST /v1/documents/{id}/commands` runs one command against a document:
//! authorize (`view` to run anything, `edit` for a writing command), load the
//! document, dispatch, and — for a write — persist the edited bytes with a bumped
//! version.
//!
//! A writing request may include `expected_version`: if present and no longer
//! matching the stored version (a concurrent write landed in between), the write
//! is rejected with 409 Conflict rather than clobbering it. Omitting it is an
//! unconditional write.

use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;
use zero_authz::ObjectRef;
use zero_command::{CommandError, CommandMeta};

use crate::auth::require_user;
use crate::authz;
use crate::commands::{DocCtx, registry};
use crate::error::{AppError, Result};
use crate::routes::AppState;
use crate::store::{DocBody, Written};

/// OpenAPI mirror of `zero_command::CommandMeta` (an external type that cannot
/// derive `ToSchema` here), so the catalogue's shape is in the published contract.
#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
pub struct CommandMetaDoc {
    id: String,
    summary: String,
    params: String,
    writes: bool,
    risk: String,
}

/// `GET /v1/commands` — the server-level command catalogue.
#[utoipa::path(
    get, path = "/v1/commands", tag = "commands",
    responses(
        (status = 200, description = "The command catalogue", body = Vec<CommandMetaDoc>),
        (status = 401, description = "No active session"),
    ),
)]
pub async fn list_commands(session: tower_sessions::Session) -> Result<Json<Vec<CommandMeta>>> {
    require_user(&session).await?;
    Ok(Json(registry().metas()))
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct RunReq {
    /// Command id to run (see `GET /v1/commands`).
    command: String,
    /// Command parameters; shape depends on the command.
    #[serde(default)]
    #[schema(value_type = Object)]
    params: Value,
    /// Optimistic-concurrency guard for a writing command: the `version` the
    /// client last read. Absent = unconditional write.
    #[serde(default)]
    expected_version: Option<i64>,
}

#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
pub struct CommandResult {
    version: i64,
    #[schema(value_type = Object)]
    result: Value,
}

/// Decide an optimistic-concurrency write against the stored version.
fn version_ok(expected: Option<i64>, current: i64) -> bool {
    match expected {
        None => true,
        Some(v) => v == current,
    }
}

/// `POST /v1/documents/{id}/commands` — run one command against the document.
#[utoipa::path(
    post, path = "/v1/documents/{id}/commands", tag = "commands",
    params(("id" = Uuid, Path, description = "Document id")),
    request_body = RunReq,
    responses(
        (status = 200, description = "Command ran; current/bumped version + result", body = CommandResult),
        (status = 400, description = "Unknown command or invalid parameters"),
        (status = 403, description = "A writing command but caller lacks edit"),
        (status = 404, description = "Document not found or not viewable"),
        (status = 409, description = "Stale expected_version (concurrent write)"),
    ),
)]
pub async fn run_command(
    State(st): State<AppState>,
    session: tower_sessions::Session,
    Path(id): Path<Uuid>,
    Json(req): Json<RunReq>,
) -> Result<Json<Value>> {
    let user = require_user(&session).await?;
    let reg = registry();
    let writes = reg
        .get(&req.command)
        .map(|c| c.meta().writes)
        .ok_or(AppError::BadRequest("unknown command"))?;

    // Authorize: `view` to run anything (404 hides non-viewable docs), `edit` for
    // a writing command.
    let can_edit = {
        let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
        let engine = authz::engine_for(&st.authz, &mut tx, user.tenant_id).await?;
        let obj = ObjectRef::new(authz::DOCUMENT, id);
        let can_view = engine.check(user.tenant_id, user.user_id, authz::VIEW, &obj);
        let can_edit = engine.check(user.tenant_id, user.user_id, authz::EDIT, &obj);
        tx.commit().await?;
        if !can_view {
            return Err(AppError::NotFound);
        }
        if writes && !can_edit {
            return Err(AppError::Forbidden);
        }
        can_edit
    };

    // Load the document (RLS-scoped) and its current version.
    let stored = st.store.read(user.tenant_id, id).await?.ok_or(AppError::NotFound)?;
    if writes && !version_ok(req.expected_version, stored.version) {
        return Err(AppError::Conflict("document was modified by another write; re-read and retry"));
    }

    let ctx = DocCtx::open(&stored.bytes)
        .map_err(|_| AppError::Internal(anyhow::anyhow!("stored document failed to parse")))?;
    let result = reg
        .dispatch(&ctx, &req.command, req.params, can_edit)
        .await
        .map_err(map_cmd_err)?;

    let mut version = stored.version;
    if writes {
        let bytes = ctx
            .serialize()
            .map_err(|e| AppError::Internal(anyhow::anyhow!("re-serialize failed: {e:?}")))?;
        let page_count = ctx.page_count();
        match st
            .store
            .write(
                user.tenant_id,
                id,
                DocBody { bytes: &bytes, page_count, version: stored.version + 1 },
                stored.version,
            )
            .await?
        {
            Written::Ok(v) => version = v,
            Written::Conflict => {
                return Err(AppError::Conflict("document was modified by another write; re-read and retry"));
            }
        }
    }
    Ok(Json(json!({ "version": version, "result": result })))
}

pub(crate) fn map_cmd_err(e: CommandError) -> AppError {
    match e {
        CommandError::Unknown(_) => AppError::BadRequest("unknown command"),
        CommandError::BadParams(_) => AppError::BadRequest("invalid command parameters"),
        CommandError::Denied => AppError::Forbidden,
        CommandError::NotFound => AppError::NotFound,
        CommandError::Failed(_) => AppError::Internal(anyhow::anyhow!("command failed")),
    }
}

#[cfg(test)]
mod tests {
    use super::version_ok;

    #[test]
    fn version_guard_semantics() {
        assert!(version_ok(None, 7), "absent expectation is unconditional");
        assert!(version_ok(Some(7), 7), "matching version proceeds");
        assert!(!version_ok(Some(6), 7), "a stale expectation conflicts");
        assert!(!version_ok(Some(8), 7), "a future/garbage expectation is refused");
    }
}
