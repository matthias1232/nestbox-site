//! Role bindings with site and environment scope. Filled by package O11.

use uuid::Uuid;

use super::ServiceContext;
use crate::domain::auth::Principal;
use crate::error::ApiError;

/// Bindings of a user.
pub async fn list(ctx: &ServiceContext, principal: &Principal, user_id: Option<Uuid>) -> Result<serde_json::Value, ApiError> {
    let _ = (ctx, principal, user_id);
    Err(ApiError::not_implemented("role_binding_service"))
}

/// Bind a role.
pub async fn create(ctx: &ServiceContext, principal: &Principal, body: serde_json::Value) -> Result<serde_json::Value, ApiError> {
    let _ = (ctx, principal, body);
    Err(ApiError::not_implemented("role_binding_service"))
}

/// Remove a binding.
pub async fn remove(ctx: &ServiceContext, principal: &Principal, id: Uuid) -> Result<(), ApiError> {
    let _ = (ctx, principal, id);
    Err(ApiError::not_implemented("role_binding_service"))
}
