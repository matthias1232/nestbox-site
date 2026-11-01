//! Per-sandbox blocked counts and grouped targets. Filled by package O03.

use uuid::Uuid;
use chrono::{DateTime, Utc};

use super::ServiceContext;
use crate::domain::auth::Principal;
use crate::error::ApiError;

/// Blocked counts per sandbox.
pub async fn summary(ctx: &ServiceContext, principal: &Principal, from: Option<DateTime<Utc>>) -> Result<serde_json::Value, ApiError> {
    let _ = (ctx, principal, from);
    Err(ApiError::not_implemented("traffic_summary_service"))
}

/// Grouped blocked targets.
pub async fn blocked_targets(ctx: &ServiceContext, principal: &Principal, sandbox_id: Option<Uuid>, from: Option<DateTime<Utc>>) -> Result<serde_json::Value, ApiError> {
    let _ = (ctx, principal, sandbox_id, from);
    Err(ApiError::not_implemented("traffic_summary_service"))
}
