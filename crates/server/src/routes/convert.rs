//! `POST /v1/convert` — stateless engine proof: raw PDF bytes in, a JSON summary
//! out, plus a save→re-open round-trip. No database, no tenant: this just proves
//! the PdfCraft engine runs inside a request.

use axum::Json;
use axum::body::Bytes;
use serde::Serialize;

use crate::commands::DocCtx;
use crate::error::{AppError, Result};

#[derive(Serialize, utoipa::ToSchema)]
pub struct ConvertResponse {
    parsed: bool,
    pages: i64,
    bytes_in: usize,
    text_preview: String,
    roundtrip_bytes: usize,
    roundtrip_ok: bool,
}

#[utoipa::path(
    post, path = "/v1/convert", tag = "engine",
    request_body(content = Vec<u8>, description = "Raw PDF bytes", content_type = "application/pdf"),
    responses(
        (status = 200, description = "Parse summary + round-trip proof", body = ConvertResponse),
        (status = 400, description = "Body is not a parseable PDF"),
    ),
)]
pub async fn convert(body: Bytes) -> Result<Json<ConvertResponse>> {
    let ctx = DocCtx::open(&body).map_err(|_| AppError::BadRequest("could not parse PDF"))?;
    let pages = ctx.page_count() as i64;

    // A short text preview (page 1), honest about documents with no extractable text.
    let text_preview = ctx
        .text(Some(vec![1]))
        .ok()
        .and_then(|v| extract_preview(&v))
        .unwrap_or_default();

    // Round-trip: save the parsed document back to PDF and re-open it.
    let out = ctx
        .serialize()
        .map_err(|e| AppError::Internal(anyhow::anyhow!("pdf save failed: {e:?}")))?;
    let roundtrip_ok = DocCtx::open(&out).is_ok();

    Ok(Json(ConvertResponse {
        parsed: true,
        pages,
        bytes_in: body.len(),
        text_preview,
        roundtrip_bytes: out.len(),
        roundtrip_ok,
    }))
}

/// Pull up to 280 chars of text out of a `text_extract` result (its shape carries
/// per-page text under `pages[].text` or a top-level `text`).
fn extract_preview(v: &serde_json::Value) -> Option<String> {
    let text = v
        .get("text")
        .and_then(|t| t.as_str())
        .map(str::to_string)
        .or_else(|| {
            v.get("pages")?
                .as_array()?
                .iter()
                .filter_map(|p| p.get("text").and_then(|t| t.as_str()))
                .collect::<Vec<_>>()
                .join("\n")
                .into()
        })?;
    Some(text.chars().take(280).collect())
}
