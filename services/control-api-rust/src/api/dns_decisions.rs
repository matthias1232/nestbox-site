//! Blocked names per sandbox and the one-click allow (ADR 0062). Filled by U01.

use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use uuid::Uuid;

use crate::api::principal::Auth;
use crate::error::ApiError;
use crate::state::AppState;

/// The body of an allow decision.
#[derive(Debug, Deserialize)]
pub struct AllowName {
    pub name: String,
    /// None allows permanently; a number opens a window.
    #[serde(default)]
    pub minutes: Option<i32>,
}

/// The names blocked for this sandbox.
pub async fn blocked_names(State(state): State<AppState>, auth: Auth, Path(id): Path<Uuid>) -> Result<Json<serde_json::Value>, ApiError> {
    let _ = (state, auth, id);
    Err(ApiError::not_implemented("dns blocked names"))
}

/// Allow one name.
pub async fn allow_name(State(state): State<AppState>, auth: Auth, Path(id): Path<Uuid>, Json(_body): Json<AllowName>) -> Result<Json<serde_json::Value>, ApiError> {
    let _ = (state, auth, id);
    Err(ApiError::not_implemented("dns allow name"))
}
