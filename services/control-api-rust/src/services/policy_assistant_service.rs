//! Rule suggestions from denied traffic. Filled by package O05.

use uuid::Uuid;
use chrono::{DateTime, Utc};

use super::ServiceContext;
use crate::domain::auth::Principal;
use crate::error::ApiError;

/// Draft suggestions in review state.
pub async fn suggest(ctx: &ServiceContext, principal: &Principal, sandbox_id: Option<Uuid>, since: Option<DateTime<Utc>>) -> Result<serde_json::Value, ApiError> {
    let _ = (ctx, principal, sandbox_id, since);
    Err(ApiError::not_implemented("policy_assistant_service"))
}
