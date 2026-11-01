//! Per-sandbox limits: ports, log size, request rate (ADR 0062). Filled by O06.

use axum::Json;
use axum::extract::{Path, State};
use uuid::Uuid;

use crate::api::principal::Auth;
use crate::error::ApiError;
use crate::state::AppState;

/// The limits of one sandbox.
pub async fn get(State(state): State<AppState>, auth: Auth, Path(id): Path<Uuid>) -> Result<Json<serde_json::Value>, ApiError> {
    let _ = (state, auth, id);
    Err(ApiError::not_implemented("sandbox limits get"))
}

/// Change the limits.
pub async fn put(State(state): State<AppState>, auth: Auth, Path(id): Path<Uuid>, Json(_body): Json<serde_json::Value>) -> Result<Json<serde_json::Value>, ApiError> {
    let _ = (state, auth, id);
    Err(ApiError::not_implemented("sandbox limits put"))
}
