//! Replay recent denials against a draft rule (ADR 0062). Filled by O04.

use axum::Json;
use axum::extract::{Path, State};
use uuid::Uuid;

use crate::api::principal::Auth;
use crate::error::ApiError;
use crate::state::AppState;

/// How the last 24 h would change with this draft.
pub async fn simulate(State(state): State<AppState>, auth: Auth, Path(id): Path<Uuid>) -> Result<Json<serde_json::Value>, ApiError> {
    let _ = (state, auth, id);
    Err(ApiError::not_implemented("rule simulation"))
}
