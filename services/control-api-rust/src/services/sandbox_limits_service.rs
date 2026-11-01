//! Per-sandbox limits. Filled by package O06.

use uuid::Uuid;

use super::ServiceContext;
use crate::domain::auth::Principal;
use crate::error::ApiError;

/// The limits.
pub async fn get(ctx: &ServiceContext, principal: &Principal, sandbox_id: Uuid) -> Result<serde_json::Value, ApiError> {
    let _ = (ctx, principal, sandbox_id);
    Err(ApiError::not_implemented("sandbox_limits_service"))
}

/// Change them.
pub async fn set(ctx: &ServiceContext, principal: &Principal, sandbox_id: Uuid, body: serde_json::Value) -> Result<serde_json::Value, ApiError> {
    let _ = (ctx, principal, sandbox_id, body);
    Err(ApiError::not_implemented("sandbox_limits_service"))
}
