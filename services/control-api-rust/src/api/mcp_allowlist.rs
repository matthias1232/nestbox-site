//! Which MCP tools a scope may call (ADR 0062). Filled by O15.

use axum::Json;
use axum::extract::{Query, State};
use serde::Deserialize;
use uuid::Uuid;

use crate::api::principal::Auth;
use crate::error::ApiError;
use crate::state::AppState;

/// The allow list scope.
#[derive(Debug, Deserialize)]
pub struct AllowlistQuery {
    #[serde(default)]
    pub sandbox_id: Option<Uuid>,
}

/// The allow lists in scope.
pub async fn get(State(state): State<AppState>, auth: Auth, Query(query): Query<AllowlistQuery>) -> Result<Json<serde_json::Value>, ApiError> {
    let _ = (state, auth, query);
    Err(ApiError::not_implemented("mcp allowlist get"))
}

/// Restrict the tools for one scope and server key.
pub async fn put(State(state): State<AppState>, auth: Auth, Json(_body): Json<serde_json::Value>) -> Result<Json<serde_json::Value>, ApiError> {
    let _ = (state, auth);
    Err(ApiError::not_implemented("mcp allowlist put"))
}
