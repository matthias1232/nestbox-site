//! TOTP second factor: setup, confirm, disable (ADR 0064). Filled by O10.

use axum::Json;
use axum::extract::State;
use serde::Deserialize;

use crate::api::principal::Auth;
use crate::error::ApiError;
use crate::state::AppState;

/// The body of a confirm or disable request.
#[derive(Debug, Deserialize)]
pub struct OtpBody {
    pub code: String,
}

/// Begin setup; answers with the one-time view of the secret.
pub async fn setup(State(state): State<AppState>, auth: Auth) -> Result<Json<serde_json::Value>, ApiError> {
    let _ = (state, auth);
    Err(ApiError::not_implemented("mfa setup"))
}

/// Confirm the secret with one code.
pub async fn verify(State(state): State<AppState>, auth: Auth, Json(_body): Json<OtpBody>) -> Result<Json<serde_json::Value>, ApiError> {
    let _ = (state, auth);
    Err(ApiError::not_implemented("mfa verify"))
}

/// Turn the factor off.
pub async fn disable(State(state): State<AppState>, auth: Auth, Json(_body): Json<OtpBody>) -> Result<Json<serde_json::Value>, ApiError> {
    let _ = (state, auth);
    Err(ApiError::not_implemented("mfa disable"))
}
