//! The organisation base privacy policy (ADR 0063). Filled by package P09.

use axum::Json;
use axum::extract::State;

use crate::api::principal::Auth;
use crate::error::ApiError;
use crate::state::AppState;

/// Read the organisation policy.
pub async fn get(State(state): State<AppState>, auth: Auth) -> Result<Json<serde_json::Value>, ApiError> {
    let _ = (state, auth);
    Err(ApiError::not_implemented("privacy org get"))
}

/// Change the organisation policy.
pub async fn put(State(state): State<AppState>, auth: Auth, Json(_body): Json<serde_json::Value>) -> Result<Json<serde_json::Value>, ApiError> {
    let _ = (state, auth);
    Err(ApiError::not_implemented("privacy org put"))
}
