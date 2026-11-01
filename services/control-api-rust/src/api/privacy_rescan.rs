//! Chat history re-scans with a local model (ADR 0063). Filled by package P07.

use axum::Json;
use axum::extract::{Query, State};
use serde::Deserialize;
use uuid::Uuid;

use crate::api::principal::Auth;
use crate::error::ApiError;
use crate::state::AppState;

/// Filters of the job list.
#[derive(Debug, Deserialize)]
pub struct RescanQuery {
    #[serde(default)]
    pub sandbox_id: Option<Uuid>,
}

/// The re-scan jobs.
pub async fn list(State(state): State<AppState>, auth: Auth, Query(query): Query<RescanQuery>) -> Result<Json<serde_json::Value>, ApiError> {
    let _ = (state, auth, query);
    Err(ApiError::not_implemented("privacy rescan list"))
}

/// Queue a re-scan; answers 202.
pub async fn start(State(state): State<AppState>, auth: Auth, Json(_body): Json<serde_json::Value>) -> Result<Json<serde_json::Value>, ApiError> {
    let _ = (state, auth);
    Err(ApiError::not_implemented("privacy rescan start"))
}
