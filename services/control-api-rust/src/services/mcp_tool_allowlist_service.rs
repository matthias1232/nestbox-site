//! Which MCP tools a scope may call. Filled by package O15.

use uuid::Uuid;

use super::ServiceContext;
use crate::domain::auth::Principal;
use crate::error::ApiError;

/// The lists in scope.
pub async fn get(ctx: &ServiceContext, principal: &Principal, sandbox_id: Option<Uuid>) -> Result<serde_json::Value, ApiError> {
    let _ = (ctx, principal, sandbox_id);
    Err(ApiError::not_implemented("mcp_tool_allowlist_service"))
}

/// Restrict the tools of a scope.
pub async fn set(ctx: &ServiceContext, principal: &Principal, body: serde_json::Value) -> Result<serde_json::Value, ApiError> {
    let _ = (ctx, principal, body);
    Err(ApiError::not_implemented("mcp_tool_allowlist_service"))
}
