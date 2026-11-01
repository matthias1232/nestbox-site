//! Incident export (CSV/JSON) and the summary of one sandbox or the environment.
//! Handlers parse and delegate. Filled by package P01.

use axum::Json;
use axum::extract::{Query, State};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use uuid::Uuid;

use crate::api::principal::Auth;
use crate::error::ApiError;
use crate::state::AppState;

/// Filters shared by export and summary.
#[derive(Debug, Deserialize)]
pub struct IncidentQuery {
    /// Restrict to one sandbox.
    #[serde(default)]
    pub sandbox_id: Option<Uuid>,
    /// Only this time and newer.
    #[serde(default)]
    pub from: Option<DateTime<Utc>>,
}

/// CSV or JSON export of the filtered incidents; never the plaintext.
pub async fn export(
    State(state): State<AppState>,
    auth: Auth,
    Query(query): Query<IncidentQuery>,
) -> Result<String, ApiError> {
    let _ = (state, auth, query);
    Err(ApiError::not_implemented("privacy export"))
}

/// Counts by action and detector.
pub async fn summary(
    State(state): State<AppState>,
    auth: Auth,
    Query(query): Query<IncidentQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let _ = (state, auth, query);
    Err(ApiError::not_implemented("privacy summary"))
}
