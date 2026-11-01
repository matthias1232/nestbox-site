//! The agent situation: SSE stream and snapshot (ADR 0060). Filled by R11.

use axum::Json;
use axum::extract::State;

use crate::error::ApiError;
use crate::state::AppState;

/// One snapshot frame; the SSE stream is filled in by R11.
pub async fn snapshot(
    State(state): State<AppState>,
    auth: crate::api::principal::Auth,
) -> Result<Json<serde_json::Value>, ApiError> {
    let _ = (state, auth);
    Err(ApiError::not_implemented("live agents snapshot"))
}

/// The live agent stream. Filled by R11; a 501 until then, so the console shows
/// "lost" rather than a silent empty page.
pub async fn stream(
    State(state): State<AppState>,
    auth: crate::api::principal::Auth,
) -> Result<axum::response::Response, ApiError> {
    let _ = (state, auth);
    Err(ApiError::not_implemented("live agents stream"))
}
