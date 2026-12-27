//! The OpenAPI 3.1 contract, derived from the handler/type annotations.
//!
//! `utoipa` collects each `#[utoipa::path]` and `#[derive(ToSchema)]` into one
//! document; `ApiDoc::openapi()` builds it. It is the single source of truth for
//! the HTTP contract — served live at `GET /v1/openapi.json` and snapshotted to
//! `openapi.json` at the repo root by a test, so the contract is reviewable in
//! diffs and the TypeScript client can be generated from it.

use utoipa::OpenApi;

use crate::{auth, routes::capabilities, routes::commands, routes::convert, routes::documents, routes::pages, routes::signing};

#[derive(OpenApi)]
#[openapi(
    info(
        title = "pdf0 API",
        description = "Multi-tenant PdfCraft PDF service on the forkable platform.",
        version = "0.0.0",
    ),
    tags(
        (name = "auth", description = "Session authentication"),
        (name = "documents", description = "Tenant-scoped documents with per-document sharing"),
        (name = "commands", description = "Document command catalogue and execution"),
        (name = "engine", description = "Stateless engine proof"),
    ),
    paths(
        auth::signup,
        auth::login,
        auth::logout,
        auth::me,
        convert::convert,
        capabilities::capabilities,
        signing::enrol,
        signing::list,
        documents::create,
        documents::import,
        documents::list,
        documents::get_one,
        documents::get_raw,
        documents::get_download,
        documents::compare,
        documents::compare_upload,
        pages::page_info,
        pages::page_png,
        pages::document_inspect,
        pages::document_text,
        documents::add_grant,
        documents::remove_grant,
        commands::list_commands,
        commands::run_command,
    ),
    components(schemas(
        auth::AuthResponse,
        auth::SignupReq,
        auth::LoginReq,
        convert::ConvertResponse,
        capabilities::Capabilities,
        signing::SigningIdentity,
        documents::CreatedDocument,
        documents::DocumentSummary,
        documents::CompareReq,
        documents::CompareResult,
        documents::GrantReq,
        pages::PageInfo,
        commands::CommandMetaDoc,
        commands::RunReq,
        commands::CommandResult,
    )),
)]
pub struct ApiDoc;

/// `GET /v1/openapi.json` — the live OpenAPI document.
pub async fn openapi_json() -> axum::Json<utoipa::openapi::OpenApi> {
    axum::Json(ApiDoc::openapi())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contract_is_complete() {
        let doc = ApiDoc::openapi();
        let json = serde_json::to_value(&doc).expect("serialize openapi");
        let paths = json["paths"].as_object().expect("paths object");
        for expected in [
            "/v1/auth/signup",
            "/v1/auth/login",
            "/v1/auth/logout",
            "/v1/auth/me",
            "/v1/convert",
            "/v1/documents",
            "/v1/documents/import",
            "/v1/documents/{id}",
            "/v1/documents/{id}/raw",
            "/v1/documents/{id}/download",
            "/v1/documents/{id}/pages",
            "/v1/documents/{id}/pages/{page}",
            "/v1/documents/{id}/inspect",
            "/v1/documents/{id}/text",
            "/v1/documents/{id}/grants",
            "/v1/commands",
            "/v1/documents/{id}/commands",
        ] {
            assert!(paths.contains_key(expected), "missing path {expected}");
        }

        let schemas = &json["components"]["schemas"];
        assert!(
            !schemas["RunReq"]["properties"]["expected_version"].is_null(),
            "RunReq must document expected_version"
        );
        assert!(
            !schemas["CommandResult"]["properties"]["version"].is_null(),
            "CommandResult must document version"
        );
    }
}
