//! Replay recent denials against a draft rule. Filled by package O04.

use uuid::Uuid;

use super::ServiceContext;
use crate::domain::auth::Principal;
use crate::error::ApiError;

/// How the last 24 h would change.
pub async fn simulate(ctx: &ServiceContext, principal: &Principal, draft_id: Uuid) -> Result<serde_json::Value, ApiError> {
    let _ = (ctx, principal, draft_id);
    Err(ApiError::not_implemented("rule_simulation_service"))
}
