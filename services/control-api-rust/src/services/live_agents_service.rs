//! The agent situation: one snapshot frame the page can refill from. Filled by package R11.


use super::ServiceContext;
use crate::domain::auth::Principal;
use crate::error::ApiError;

/// Agents and their recent targets.
pub async fn snapshot(ctx: &ServiceContext, principal: &Principal) -> Result<serde_json::Value, ApiError> {
    let _ = (ctx, principal);
    Err(ApiError::not_implemented("live_agents_service"))
}
