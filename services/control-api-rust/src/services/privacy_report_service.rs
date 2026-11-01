//! Incident export and summary. Filled by package P01.

use uuid::Uuid;
use chrono::{DateTime, Utc};

use super::ServiceContext;
use crate::domain::auth::Principal;
use crate::error::ApiError;

/// CSV of the filtered incidents.
pub async fn export(ctx: &ServiceContext, principal: &Principal, sandbox_id: Option<Uuid>, from: Option<DateTime<Utc>>) -> Result<String, ApiError> {
    let _ = (ctx, principal, sandbox_id, from);
    Err(ApiError::not_implemented("privacy_report_service"))
}

/// Counts by action and detector.
pub async fn summary(ctx: &ServiceContext, principal: &Principal, sandbox_id: Option<Uuid>, from: Option<DateTime<Utc>>) -> Result<serde_json::Value, ApiError> {
    let _ = (ctx, principal, sandbox_id, from);
    Err(ApiError::not_implemented("privacy_report_service"))
}
