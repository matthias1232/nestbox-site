//! The TOTP second factor; the secret lives in the vault. Filled by package O10.


use super::ServiceContext;
use crate::domain::auth::Principal;
use crate::error::ApiError;

/// Begin setup.
pub async fn setup(ctx: &ServiceContext, principal: &Principal) -> Result<serde_json::Value, ApiError> {
    let _ = (ctx, principal);
    Err(ApiError::not_implemented("mfa_service"))
}

/// Confirm the secret.
pub async fn verify(ctx: &ServiceContext, principal: &Principal, code: &str) -> Result<(), ApiError> {
    let _ = (ctx, principal, code);
    Err(ApiError::not_implemented("mfa_service"))
}

/// Turn it off.
pub async fn disable(ctx: &ServiceContext, principal: &Principal, code: Option<&str>) -> Result<(), ApiError> {
    let _ = (ctx, principal, code);
    Err(ApiError::not_implemented("mfa_service"))
}
