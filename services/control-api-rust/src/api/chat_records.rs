//! Chat records with before/after; the original is encrypted at rest (ADR 0061).
//! Filled by package P06.

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use uuid::Uuid;

use crate::api::principal::Auth;
use crate::error::ApiError;
use crate::state::AppState;

/// Paging for the chat list.
#[derive(Debug, Deserialize)]
pub struct ChatQuery {
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default = "default_limit")]
    pub limit: i64,
}

fn default_limit() -> i64 {
    50
}

/// The records of one sandbox.
pub async fn list(State(state): State<AppState>, auth: Auth, Path(id): Path<Uuid>, Query(query): Query<ChatQuery>) -> Result<Json<serde_json::Value>, ApiError> {
    let _ = (state, auth, id, query);
    Err(ApiError::not_implemented("chat records list"))
}

/// One record, with the original only for permitted viewers.
pub async fn get(State(state): State<AppState>, auth: Auth, Path((id, chat)): Path<(Uuid, Uuid)>) -> Result<Json<serde_json::Value>, ApiError> {
    let _ = (state, auth, id, chat);
    Err(ApiError::not_implemented("chat records get"))
}

/// One chat record handed over by the accounting proxy, authenticated like usage.
pub async fn internal_record(State(state): State<AppState>, headers: HeaderMap, Json(_body): Json<serde_json::Value>) -> Result<StatusCode, ApiError> {
    super::accounting::authorised(&headers)?;
    let _ = state;
    Ok(StatusCode::ACCEPTED)
}
