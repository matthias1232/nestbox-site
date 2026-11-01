//! Per-sandbox routing of subscription model traffic through the accounting proxy, and the per-agent exports both sign-in modes produce. Filled by package R03.

use uuid::Uuid;

use super::ServiceContext;
use crate::domain::auth::Principal;
use crate::error::ApiError;

/// The routing choice of one sandbox.
pub async fn get(ctx: &ServiceContext, principal: &Principal, sandbox_id: Uuid) -> Result<serde_json::Value, ApiError> {
    let _ = (ctx, principal, sandbox_id);
    Err(ApiError::not_implemented("agent_routing_service"))
}

/// Change the choice; agent files are rewritten and idle agents restart.
pub async fn set(ctx: &ServiceContext, principal: &Principal, sandbox_id: Uuid, via_accounting: bool) -> Result<serde_json::Value, ApiError> {
    let _ = (ctx, principal, sandbox_id, via_accounting);
    Err(ApiError::not_implemented("agent_routing_service"))
}

/// The flag with its default.
pub async fn subscription_via_accounting(ctx: &ServiceContext, env_id: Uuid, sandbox_id: Uuid) -> Result<bool, ApiError> {
    let _ = (ctx, env_id, sandbox_id);
    Ok(true)
}

/// Write the per-agent exports this choice produces.
pub async fn apply_for(ctx: &ServiceContext, environment_id: Uuid, sandbox_id: Uuid) -> Result<(), ApiError> {
    let _ = (ctx, environment_id, sandbox_id);
    Ok(())
}
