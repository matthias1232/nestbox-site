//! Per-sandbox blocked counts and grouped blocked targets (ADR 0062). Filled by O03.

use axum::Json;
use axum::extract::{Query, State};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use uuid::Uuid;

use crate::api::principal::Auth;
use crate::error::ApiError;
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct TrafficSummaryQuery {
    #[serde(default)]
    pub from: Option<DateTime<Utc>>,
    #[serde(default)]
    pub sandbox_id: Option<Uuid>,
}

/// Counts per sandbox since `from` (default: one hour).
pub async fn summary(State(state): State<AppState>, auth: Auth, Query(query): Query<TrafficSummaryQuery>) -> Result<Json<serde_json::Value>, ApiError> {
    let _ = (state, auth, query);
    Err(ApiError::not_implemented("traffic summary"))
}

/// Grouped blocked targets.
pub async fn blocked_targets(State(state): State<AppState>, auth: Auth, Query(query): Query<TrafficSummaryQuery>) -> Result<Json<serde_json::Value>, ApiError> {
    let _ = (state, auth, query);
    Err(ApiError::not_implemented("blocked targets"))
}
