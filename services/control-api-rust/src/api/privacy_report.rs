//! Incident export (CSV/JSON) and the summary of one sandbox or the environment.
//!
//! The handlers parse and delegate. What they add is the shape of a download:
//! the content type, a file name, and `Cache-Control: no-store`, because a DLP
//! export is evidence and a browser cache is not a place to keep it.

use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use uuid::Uuid;

use crate::api::principal::Auth;
use crate::error::ApiError;
use crate::services::privacy_report_service::{self, ExportFormat};
use crate::services::privacy_service::IncidentQuery as ServiceQuery;
use crate::state::AppState;

/// Filters shared by export and summary, plus the download format.
#[derive(Debug, Deserialize)]
pub struct IncidentQuery {
    /// Restrict to one sandbox; absent means the whole environment.
    #[serde(default)]
    pub sandbox_id: Option<Uuid>,
    /// A detector name.
    #[serde(default)]
    pub detector: Option<String>,
    /// `blocked`, `replaced`, `redacted`, `allowed`, `would_block`,
    /// `would_replace`.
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
    /// `csv` (default) or `json`.
    #[serde(default)]
    pub format: Option<String>,
}

impl IncidentQuery {
    /// The service-side filters.
    fn filter(&self) -> ServiceQuery {
        ServiceQuery {
            sandbox_id: self.sandbox_id,
            detector: self.detector.clone(),
            action: self.action.clone(),
            source: self.source.clone(),
            from: self.from,
            to: self.to,
        }
    }
}

/// CSV or JSON export of the filtered incidents; never the plaintext.
pub async fn export(
    State(state): State<AppState>,
    auth: Auth,
    Query(query): Query<IncidentQuery>,
) -> Result<impl axum::response::IntoResponse, ApiError> {
    let format = ExportFormat::parse(query.format.as_deref().unwrap_or("csv"))
        .ok_or_else(|| ApiError::validation("format must be csv or json."))?;
    let body = privacy_report_service::export(
        &state.services,
        &auth.principal,
        query.filter(),
        format,
    )
    .await?;
    let name = format!(
        "privacy-incidents-{}-{}.{}",
        privacy_report_service::sandbox_label(query.sandbox_id),
        privacy_report_service::window_label(query.from, query.to),
        format.extension()
    );
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(format.content_type())
            .map_err(|_| ApiError::internal("The export content type is not a valid header."))?,
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&format!("attachment; filename=\"{name}\""))
            .map_err(|_| ApiError::internal("The export file name is not a valid header."))?,
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok((StatusCode::OK, headers, body))
}

/// Counts by action and detector, and the time of the newest incident.
pub async fn summary(
    State(state): State<AppState>,
    auth: Auth,
    Query(query): Query<IncidentQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    Ok(Json(
        privacy_report_service::summary(&state.services, &auth.principal, query.filter()).await?,
    ))
}
