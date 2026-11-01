//! The organisation base policy and system-wide sandbox name resolution. Filled by package P09.

use uuid::Uuid;

use super::ServiceContext;
use crate::domain::auth::Principal;
use crate::error::ApiError;

/// The base policy.
pub async fn get(ctx: &ServiceContext, principal: &Principal) -> Result<serde_json::Value, ApiError> {
    let _ = (ctx, principal);
    Err(ApiError::not_implemented("privacy_org_service"))
}

/// Change it.
pub async fn put(ctx: &ServiceContext, principal: &Principal, body: serde_json::Value) -> Result<serde_json::Value, ApiError> {
    let _ = (ctx, principal, body);
    Err(ApiError::not_implemented("privacy_org_service"))
}

/// The row as the other readers merge it.
pub async fn org_settings(ctx: &ServiceContext, environment_id: Uuid) -> Result<Option<serde_json::Value>, ApiError> {
    let _ = (ctx, environment_id);
    Ok(None)
}

/// (environment, sandbox) by name.
pub async fn environment_of_sandbox(ctx: &ServiceContext, sandbox_name: &str) -> Result<Option<(Uuid, Uuid)>, ApiError> {
    let _ = (ctx, sandbox_name);
    Ok(None)
}
