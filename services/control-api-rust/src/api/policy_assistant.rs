//! Rule suggestions from denied traffic (ADR 0062). Filled by O05.

use axum::Json;
use axum::extract::State;
use serde::Deserialize;

use crate::api::principal::Auth;
use crate::error::ApiError;
use crate::state::AppState;

/// The body of a suggestion request.
#[derive(Debug, Deserialize)]
pub struct SuggestRequest {
    #[serde(default)]
    pub sandbox_id: Option<uuid::Uuid>,
    #[serde(default)]
    pub since: Option<chrono::DateTime<chrono::Utc>>,
}

/// Draft suggestions in review state; nothing is allowed without a person.
pub async fn suggest(State(state): State<AppState>, auth: Auth, Json(_body): Json<SuggestRequest>) -> Result<Json<serde_json::Value>, ApiError> {
    let _ = (state, auth);
    Err(ApiError::not_implemented("policy assistant"))
}
