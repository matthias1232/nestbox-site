//! The allowlist: exempt one found value by its fingerprint (ADR 0062).
//! Handlers parse and delegate. Filled by package P04.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::Deserialize;
use uuid::Uuid;

use crate::api::principal::Auth;
use crate::error::ApiError;
use crate::state::AppState;

/// The body of a new allowlist entry.
#[derive(Debug, Deserialize)]
pub struct AllowEntry {
    /// This sandbox, or the whole environment.
    #[serde(default)]
    pub sandbox_id: Option<Uuid>,
    pub detector: String,
    /// SHA-256 of the value; the value itself is never sent.
    pub value_fingerprint: String,
    #[serde(default)]
    pub destination: Option<String>,
    pub reason: String,
    #[serde(default)]
    pub expires_at: Option<chrono::DateTime<chrono::Utc>>,
}

/// The allowlist of the environment or one sandbox.
pub async fn list(State(state): State<AppState>, auth: Auth) -> Result<Json<serde_json::Value>, ApiError> {
    let _ = (state, auth);
    Err(ApiError::not_implemented("privacy allowlist list"))
}

/// Add an entry.
pub async fn create(State(state): State<AppState>, auth: Auth, Json(_body): Json<AllowEntry>) -> Result<(StatusCode, Json<serde_json::Value>), ApiError> {
    let _ = (state, auth);
    Err(ApiError::not_implemented("privacy allowlist create"))
}

/// Remove an entry.
pub async fn remove(State(state): State<AppState>, auth: Auth, Path(id): Path<Uuid>) -> Result<StatusCode, ApiError> {
    let _ = (state, auth, id);
    Err(ApiError::not_implemented("privacy allowlist remove"))
}

/// Allow the value of one incident.
pub async fn allow_incident(State(state): State<AppState>, auth: Auth, Path(id): Path<Uuid>, Json(_body): Json<serde_json::Value>) -> Result<Json<serde_json::Value>, ApiError> {
    let _ = (state, auth, id);
    Err(ApiError::not_implemented("privacy allow from incident"))
}
