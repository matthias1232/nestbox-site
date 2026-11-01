//! The encrypted holding for show-once. Filled by package P05.

use uuid::Uuid;

use super::ServiceContext;
use crate::domain::auth::Principal;
use crate::error::ApiError;

/// Encrypt the value into the holding.
pub async fn hold(ctx: &ServiceContext, environment_id: Uuid, incident_id: Uuid, value: &str) -> Result<(), ApiError> {
    let _ = (ctx, environment_id, incident_id, value);
    Ok(())
}

/// Show once and delete.
pub async fn reveal(ctx: &ServiceContext, principal: &Principal, incident_id: Uuid) -> Result<serde_json::Value, ApiError> {
    let _ = (ctx, principal, incident_id);
    Err(ApiError::not_implemented("privacy_reveal_service"))
}

/// Remove expired holders.
pub async fn purge_expired(ctx: &ServiceContext) -> Result<u64, ApiError> {
    let _ = (ctx);
    Ok(0)
}
