//! Per-sandbox subscription routing through the accounting proxy (ADR 0059).
//! Filled by package R03.

use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use uuid::Uuid;

use crate::api::principal::Auth;
use crate::error::ApiError;
use crate::state::AppState;

/// The body of a routing change.
#[derive(Debug, Deserialize)]
pub struct AgentRouting {
    pub subscription_via_accounting: bool,
}

/// The routing choice of one sandbox.
pub async fn get(State(state): State<AppState>, auth: Auth, Path(id): Path<Uuid>) -> Result<Json<serde_json::Value>, ApiError> {
    let _ = (state, auth, id);
    Err(ApiError::not_implemented("agent routing get"))
}

/// Change the routing choice.
pub async fn put(State(state): State<AppState>, auth: Auth, Path(id): Path<Uuid>, Json(_body): Json<AgentRouting>) -> Result<Json<serde_json::Value>, ApiError> {
    let _ = (state, auth, id);
    Err(ApiError::not_implemented("agent routing put"))
}
