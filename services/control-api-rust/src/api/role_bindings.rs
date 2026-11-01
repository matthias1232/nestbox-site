//! Role bindings with site and environment scope (ADR 0064). Filled by O11.

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use serde::Deserialize;
use uuid::Uuid;

use crate::api::principal::Auth;
use crate::error::ApiError;
use crate::state::AppState;

/// Filters of the binding list.
#[derive(Debug, Deserialize)]
pub struct BindingQuery {
    #[serde(default)]
    pub user_id: Option<Uuid>,
}

/// Bindings of a user.
pub async fn list(State(state): State<AppState>, auth: Auth, Query(query): Query<BindingQuery>) -> Result<Json<serde_json::Value>, ApiError> {
    let _ = (state, auth, query);
    Err(ApiError::not_implemented("role bindings list"))
}

/// Bind a role to a scope.
pub async fn create(State(state): State<AppState>, auth: Auth, Json(_body): Json<serde_json::Value>) -> Result<(StatusCode, Json<serde_json::Value>), ApiError> {
    let _ = (state, auth);
    Err(ApiError::not_implemented("role bindings create"))
}

/// Remove a binding.
pub async fn remove(State(state): State<AppState>, auth: Auth, Path(id): Path<Uuid>) -> Result<StatusCode, ApiError> {
    let _ = (state, auth, id);
    Err(ApiError::not_implemented("role bindings remove"))
}
