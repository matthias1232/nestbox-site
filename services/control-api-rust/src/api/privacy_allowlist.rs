//! The allowlist: exempt one found value by its fingerprint (ADR 0062).
//!
//! The handlers parse and delegate. Which permission is enough (an environment
//! decision or a sandbox's own), what a valid fingerprint is, and who may allow
//! a credential all live in `services::privacy_allowlist_service`, so the rule has
//! one home rather than one per route.
//!
//! Nothing here ever returns a found value. A row carries a detector, a SHA-256
//! fingerprint and a reason; the value itself is never stored, so it cannot be
//! served back.

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use serde::Deserialize;
use uuid::Uuid;

use crate::api::principal::Auth;
use crate::error::ApiError;
use crate::services::privacy_allowlist_service::{self, AllowRequest};
use crate::state::AppState;

/// Which sandbox's entries to list, or the environment's when omitted.
#[derive(Debug, Deserialize)]
pub struct AllowlistQuery {
    /// The sandbox whose entries apply; omitted means the whole environment.
    #[serde(default)]
    pub sandbox_id: Option<Uuid>,
}

/// The body of a one-click allow from an incident.
#[derive(Debug, Deserialize)]
pub struct AllowIncidentBody {
    /// `sandbox` (the default) or `environment`.
    #[serde(default = "sandbox_scope")]
    pub scope: String,
    /// How long the exemption lasts; omitted means for good.
    #[serde(default)]
    pub minutes: Option<i32>,
}

/// The default scope of a one-click allow: the sandbox the value appeared in.
fn sandbox_scope() -> String {
    "sandbox".to_string()
}

/// The entries that apply to one sandbox, or every entry of the environment.
pub async fn list(
    State(state): State<AppState>,
    auth: Auth,
    Query(query): Query<AllowlistQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let value =
        privacy_allowlist_service::list(&state.services, &auth.principal, query.sandbox_id).await?;
    Ok(Json(value))
}

/// Add an entry.
pub async fn create(
    State(state): State<AppState>,
    auth: Auth,
    Json(body): Json<AllowRequest>,
) -> Result<(StatusCode, Json<serde_json::Value>), ApiError> {
    let value = privacy_allowlist_service::create(&state.services, &auth.principal, body).await?;
    Ok((StatusCode::CREATED, Json(value)))
}

/// Remove an entry.
pub async fn remove(
    State(state): State<AppState>,
    auth: Auth,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    privacy_allowlist_service::remove(&state.services, &auth.principal, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Allow the value of one incident, for its sandbox or for the environment.
pub async fn allow_incident(
    State(state): State<AppState>,
    auth: Auth,
    Path(id): Path<Uuid>,
    Json(body): Json<AllowIncidentBody>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let value = privacy_allowlist_service::allow_incident(
        &state.services,
        &auth.principal,
        id,
        &body.scope,
        body.minutes,
    )
    .await?;
    Ok(Json(value))
}
