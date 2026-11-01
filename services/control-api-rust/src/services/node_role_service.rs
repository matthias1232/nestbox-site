//! Node role: sandboxes, models or both. Filled by package O13.

use uuid::Uuid;

use super::ServiceContext;
use crate::domain::auth::Principal;
use crate::error::ApiError;

/// Choose what a node carries.
pub async fn set(ctx: &ServiceContext, principal: &Principal, node_id: Uuid, role: &str) -> Result<serde_json::Value, ApiError> {
    let _ = (ctx, principal, node_id, role);
    Err(ApiError::not_implemented("node_role_service"))
}
