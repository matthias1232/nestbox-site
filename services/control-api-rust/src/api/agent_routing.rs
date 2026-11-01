//! Per-sandbox subscription routing through the accounting proxy (ADR 0059).
//!
//! Two routes and nothing else: read the choice, change the choice. Changing it
//! rewrites agent files and restarts idle subscription agents, which is the
//! service's business, not the handler's.

use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use uuid::Uuid;

use crate::api::principal::Auth;
use crate::error::ApiError;
use crate::services::agent_routing_service;
use crate::state::AppState;

/// The body of a routing change.
#[derive(Debug, Deserialize)]
pub struct AgentRouting {
    /// True when subscription traffic goes through the accounting proxy.
    pub subscription_via_accounting: bool,
}

/// The routing choice of one sandbox.
pub async fn get(
    State(state): State<AppState>,
    auth: Auth,
    Path(id): Path<Uuid>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let value = agent_routing_service::get(&state.services, &auth.principal, id).await?;
    Ok(Json(value))
}

/// Change the routing choice.
pub async fn put(
    State(state): State<AppState>,
    auth: Auth,
    Path(id): Path<Uuid>,
    Json(body): Json<AgentRouting>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let value =
        agent_routing_service::set(&state.services, &auth.principal, id, body.subscription_via_accounting)
            .await?;
    Ok(Json(value))
}
