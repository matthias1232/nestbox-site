//! Blocked names per sandbox and the one-click allow. Filled by package U01.

use uuid::Uuid;

use super::ServiceContext;
use crate::domain::auth::Principal;
use crate::error::ApiError;

/// Names blocked for this sandbox.
pub async fn blocked_names(ctx: &ServiceContext, principal: &Principal, sandbox_id: Uuid) -> Result<serde_json::Value, ApiError> {
    let _ = (ctx, principal, sandbox_id);
    Err(ApiError::not_implemented("dns_decision_service"))
}

/// Allow a name here.
pub async fn allow_name(ctx: &ServiceContext, principal: &Principal, sandbox_id: Uuid, name: &str, minutes: Option<i32>) -> Result<serde_json::Value, ApiError> {
    let _ = (ctx, principal, sandbox_id, name, minutes);
    Err(ApiError::not_implemented("dns_decision_service"))
}
