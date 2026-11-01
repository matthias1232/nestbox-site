//! Content privacy (DLP): the policy, a single filter test, incidents, purge.
//!
//! The handlers parse and delegate; the rules live in `services::privacy_service`
//! and the pure mode matrix in `domain::privacy`. Nothing here ever returns a
//! detected value: the service hands back masked strings and fingerprints only.

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::api::principal::Auth;
use crate::domain::privacy::{Detector, PrivacySettings, PrivacyUpdate};
use crate::error::ApiError;
use crate::services::privacy_service::{self, IncidentQuery, InspectInput, InspectResult};
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct ScopeQuery {
    pub sandbox_id: Option<Uuid>,
    #[serde(default)]
    pub limit: Option<i64>,
}

/// One detector as the console lists it.
#[derive(Debug, Serialize, ToSchema)]
pub struct DetectorView {
    pub key: String,
    pub label: String,
    pub default_action: String,
}

/// The settings screen: the effective row and the catalog it refers to.
#[derive(Debug, Serialize, ToSchema)]
pub struct SettingsView {
    pub settings: PrivacySettings,
    pub detectors: Vec<DetectorView>,
}

fn catalog() -> Vec<DetectorView> {
    Detector::ALL
        .iter()
        .map(|detector| DetectorView {
            key: detector.as_str().to_string(),
            label: detector.title().to_string(),
            default_action: detector.default_action().as_str().to_string(),
        })
        .collect()
}

/// The environment default, or one sandbox's effective settings.
pub async fn get_settings(
    State(state): State<AppState>,
    auth: Auth,
    Query(scope): Query<ScopeQuery>,
) -> Result<Json<SettingsView>, ApiError> {
    let settings =
        privacy_service::effective_settings(&state.services, &auth.principal, scope.sandbox_id).await?;
    Ok(Json(SettingsView { settings, detectors: catalog() }))
}

/// A save request: the scope from the body, the values from the update.
#[derive(Debug, Deserialize, ToSchema)]
pub struct SaveBody {
    #[serde(default)]
    pub sandbox_id: Option<Uuid>,
    #[serde(flatten)]
    pub update: PrivacyUpdate,
}

/// Replace the policy for the environment (`sandbox_id` absent) or one sandbox.
pub async fn put_settings(
    State(state): State<AppState>,
    auth: Auth,
    Json(body): Json<SaveBody>,
) -> Result<Json<SettingsView>, ApiError> {
    let settings = privacy_service::set_settings(
        &state.services,
        &auth.principal,
        body.sandbox_id,
        body.update,
    )
    .await?;
    Ok(Json(SettingsView { settings, detectors: catalog() }))
}

/// Drop a sandbox's override so it inherits the environment default again.
pub async fn clear_settings(
    State(state): State<AppState>,
    auth: Auth,
    Path(sandbox_id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    privacy_service::clear_settings(&state.services, &auth.principal, sandbox_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// One filter test.
#[derive(Debug, Deserialize, ToSchema)]
pub struct InspectBody {
    pub sandbox_id: Uuid,
    /// `inbound` (into the model) or `outbound` (back to the agent).
    pub direction: String,
    pub content: String,
    #[serde(default)]
    pub destination: Option<String>,
}

/// Run the policy over one piece of text and answer what would be sent.
pub async fn inspect(
    State(state): State<AppState>,
    auth: Auth,
    Json(body): Json<InspectBody>,
) -> Result<Json<InspectResult>, ApiError> {
    let direction = privacy_service::Direction::parse(&body.direction)
        .ok_or_else(|| ApiError::validation("direction must be 'inbound' or 'outbound'."))?;
    let mut input = InspectInput::new(body.sandbox_id, direction, &body.content);
    input.destination = body.destination.as_deref();
    Ok(Json(
        privacy_service::inspect(&state.services, &auth.principal, input).await?,
    ))
}

/// The filters of the incident list, as the console sends them.
///
/// Every one is optional: the screen has a sandbox selector that starts empty,
/// and the review's missing feature was the view across the environment.
#[derive(Debug, Deserialize, ToSchema)]
pub struct IncidentListQuery {
    /// One sandbox, or the whole environment when absent.
    #[serde(default)]
    pub sandbox_id: Option<Uuid>,
    /// A detector name.
    #[serde(default)]
    pub detector: Option<String>,
    /// `blocked`, `replaced`, `redacted`, `allowed`, `would_block`,
    /// `would_replace`, or a configured action name.
    #[serde(default)]
    pub action: Option<String>,
    /// `filter`, `document` or `ai_rescan`.
    #[serde(default)]
    pub source: Option<String>,
    /// Only this time and newer.
    #[serde(default)]
    pub from: Option<DateTime<Utc>>,
    /// Only this time and older.
    #[serde(default)]
    pub to: Option<DateTime<Utc>>,
    /// The cursor of the previous page.
    #[serde(default)]
    pub cursor: Option<String>,
    /// Page size, at most 500.
    #[serde(default)]
    pub limit: Option<i64>,
}

impl IncidentListQuery {
    /// The service-side filters, which is also where an unknown value becomes a
    /// 422 rather than an empty page.
    fn filter(&self) -> IncidentQuery {
        IncidentQuery {
            sandbox_id: self.sandbox_id,
            detector: self.detector.clone(),
            action: self.action.clone(),
            source: self.source.clone(),
            from: self.from,
            to: self.to,
        }
    }
}

/// The incidents of one sandbox or the whole environment, filtered and paged.
pub async fn get_incidents(
    State(state): State<AppState>,
    auth: Auth,
    Query(query): Query<IncidentListQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let page = privacy_service::incidents(
        &state.services,
        &auth.principal,
        query.filter(),
        query.cursor.clone(),
        query.limit.unwrap_or(50),
    )
    .await?;
    Ok(Json(serde_json::json!({
        "items": page.items,
        "next_cursor": page.next_cursor,
    })))
}

/// How many days of incidents to keep.
#[derive(Debug, Deserialize, ToSchema)]
pub struct PurgeBody {
    #[serde(default = "default_days")]
    pub days: i64,
}

fn default_days() -> i64 {
    30
}

/// Delete incidents older than `days`. Admin only.
pub async fn purge(
    State(state): State<AppState>,
    auth: Auth,
    Json(body): Json<PurgeBody>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let removed = privacy_service::purge(&state.services, &auth.principal, body.days).await?;
    // `scope` says what was purged: the environment, not one sandbox. The old
    // page text claimed "only this sandbox", which was never true.
    Ok(Json(serde_json::json!({
        "removed": removed,
        "older_than_days": body.days,
        "scope": "environment",
    })))
}
