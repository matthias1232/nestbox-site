//! Show a found value once: deleted on the first read, at most 24 h held (ADR 0061).
//! Filled by package P05.

use axum::extract::{Path, State};
use uuid::Uuid;

use crate::api::principal::Auth;
use crate::error::ApiError;
use crate::state::AppState;

/// Show the value once; the second call gets 410.
pub async fn reveal(State(state): State<AppState>, auth: Auth, Path(id): Path<Uuid>) -> Result<axum::Json<serde_json::Value>, ApiError> {
    let _ = (state, auth, id);
    Err(ApiError::not_implemented("privacy reveal"))
}
