//! Node role: sandboxes, models, or both (ADR 0064). Filled by O13.

use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use uuid::Uuid;

use crate::api::principal::Auth;
use crate::error::ApiError;
use crate::state::AppState;

/// The body of a role change.
#[derive(Debug, Deserialize)]
pub struct NodeRole {
    /// `sandboxes`, `models` or `both`.
    pub role: String,
}

/// Choose what a node carries.
pub async fn put(State(state): State<AppState>, auth: Auth, Path(id): Path<Uuid>, Json(_body): Json<NodeRole>) -> Result<Json<serde_json::Value>, ApiError> {
    let _ = (state, auth, id);
    Err(ApiError::not_implemented("node role put"))
}
