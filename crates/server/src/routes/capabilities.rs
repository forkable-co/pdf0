//! `/v1/capabilities` — what optional features this deployment offers, so the SPA
//! can show only what actually works (honest state). Public: no document or tenant
//! data, just server configuration flags.

use axum::Json;
use axum::extract::State;
use serde::Serialize;

use crate::routes::AppState;

/// Optional server features. Extend as more become deployment-gated.
#[derive(Serialize, utoipa::ToSchema)]
pub struct Capabilities {
    /// OCR is available on this deployment. When false the UI offers no OCR.
    pub ocr: bool,
    /// The OCR engine the server will use (`ocrs` or `tesseract`), or null when
    /// OCR is off. The UI names it on `ocr_recognize` (whose own default is `ocrs`).
    pub ocr_engine: Option<String>,
}

/// `GET /v1/capabilities` — the deployment's optional-feature flags.
#[utoipa::path(
    get, path = "/v1/capabilities", tag = "capabilities",
    responses((status = 200, description = "The deployment's optional features", body = Capabilities)),
)]
pub async fn capabilities(State(st): State<AppState>) -> Json<Capabilities> {
    Json(Capabilities { ocr: st.ocr_engine.is_some(), ocr_engine: st.ocr_engine.clone() })
}
