//! Per-sandbox routing of subscription model traffic through the accounting
//! proxy, and the per-agent exports both sign-in modes produce (ADR 0059,
//! decision D1).
//!
//! An agent in subscription mode keeps its own OAuth login; Nestbox only changes
//! where its requests go. With the switch on, the requests travel through the
//! accounting proxy's pass-through path (`/s/<sandbox>/u/https/api.anthropic.com`),
//! which forwards the agent's own `authorization` header unchanged. Usage, chat
//! records and the privacy filter therefore cover subscription traffic too, while
//! the login itself still goes straight to the login hosts.
//!
//! The switch is per sandbox and defaults to on. Turning it off restores the plain
//! direct connection, which is what every sandbox had before this existed.
//!
//! Nothing here restarts a container: the choice becomes a small environment file
//! the launcher sources, so the next process of that agent sees it.

use std::collections::BTreeMap;

use uuid::Uuid;

use super::{
    agent_auth_service, agent_launch_service, provider_service, require, sandbox_service,
    ServiceContext,
};
use crate::domain::agent_auth::{AgentAuthMode, AgentKind, RestartPolicy};
use crate::domain::auth::{Permission, Principal};
use crate::domain::sandbox::{Sandbox, SandboxStatus};
use crate::error::ApiError;
use crate::store::TenantScope;
use crate::store::postgres::agent_routing as routing_store;
use crate::store::postgres::sandboxes as sandbox_store;

/// The upstream host a subscription-mode Claude Code talks to.
///
/// It is named in the path, not resolved by the proxy: the agent's own token
/// belongs to this exact host, so nothing else may be tried with it.
const ANTHROPIC_API_HOST: &str = "api.anthropic.com";

/// The routing choice of one sandbox.
pub async fn get(
    ctx: &ServiceContext,
    principal: &Principal,
    sandbox_id: Uuid,
) -> Result<serde_json::Value, ApiError> {
    require(principal, Permission::SandboxRead)?;
    // The sandbox is loaded for its 404: a missing row means "never switched",
    // a missing sandbox means "not yours", and only one of those is an answer.
    let _sandbox = load_sandbox(ctx, principal, sandbox_id).await?;
    let stored = read_stored(ctx, principal, sandbox_id).await?;
    Ok(serde_json::json!({ "subscription_via_accounting": stored.unwrap_or(true) }))
}

/// Change the choice; agent files are rewritten and idle agents restart.
pub async fn set(
    ctx: &ServiceContext,
    principal: &Principal,
    sandbox_id: Uuid,
    via_accounting: bool,
) -> Result<serde_json::Value, ApiError> {
    require(principal, Permission::SandboxWrite)?;
    let sandbox = load_sandbox(ctx, principal, sandbox_id).await?;

    {
        let mut scope = TenantScope::begin_for(&ctx.pool, principal)
            .await
            .map_err(ApiError::from)?;
        routing_store::set(&mut scope, sandbox_id, via_accounting)
            .await
            .map_err(ApiError::from)?;
        crate::store::postgres::audit::record(
            &mut scope,
            crate::store::postgres::audit::NewAuditEvent {
                actor_id: Some(principal.user_id),
                actor_label: &principal.display_name,
                kind: "sandbox.agent_routing",
                subject_type: Some("sandbox"),
                subject_id: Some(sandbox_id),
                detail: &serde_json::json!({ "subscription_via_accounting": via_accounting }),
                request_id: None,
            },
        )
        .await
        .map_err(ApiError::from)?;
        scope.commit().await.map_err(ApiError::from)?;
    }

    // The agent files carry the base URLs, so they are rebuilt before anything is
    // restarted. A failure is logged rather than returned: the stored choice is
    // the truth, and the next write of the agent files applies it again.
    if sandbox.status == SandboxStatus::Running {
        if let Err(error) =
            sandbox_service::write_agent_files(ctx, sandbox.environment_id, sandbox_id).await
        {
            tracing::warn!(
                sandbox = %sandbox.name,
                code = error.code.0,
                "agent files not rewritten after a routing change"
            );
        }
    }
    if let Err(error) = apply_for(ctx, sandbox.environment_id, sandbox_id).await {
        tracing::warn!(
            sandbox = %sandbox.name,
            code = error.code.0,
            "subscription exports not written after a routing change"
        );
    }

    // Only agents in subscription mode are affected: a gateway agent's base URL
    // names the model router and does not depend on this switch.
    for agent in subscription_agents(ctx, sandbox.environment_id, sandbox_id).await {
        if let Err(error) =
            agent_auth_service::restart(ctx, principal, sandbox_id, agent, RestartPolicy::Idle).await
        {
            tracing::warn!(
                sandbox = %sandbox.name,
                agent = agent.as_str(),
                code = error.code.0,
                "subscription agent not restarted after a routing change"
            );
        }
    }

    ctx.bus
        .publish(crate::domain::telemetry::LiveEvent::SandboxControlChanged {
            sandbox_id: Some(sandbox_id),
            environment_id: sandbox.environment_id,
            what: "agent_routing".to_string(),
            detail: serde_json::json!({ "subscription_via_accounting": via_accounting }),
        });
    get(ctx, principal, sandbox_id).await
}

/// The flag with its default.
///
/// A sandbox nobody switched has no row; it routes through the accounting proxy,
/// because that is the behaviour that makes usage and privacy cover the traffic.
pub async fn subscription_via_accounting(
    ctx: &ServiceContext,
    env_id: Uuid,
    sandbox_id: Uuid,
) -> Result<bool, ApiError> {
    let mut scope = TenantScope::begin(&ctx.pool, env_id)
        .await
        .map_err(ApiError::from)?;
    let stored = routing_store::get(&mut scope, sandbox_id)
        .await
        .map_err(ApiError::from)?;
    scope.commit().await.map_err(ApiError::from)?;
    Ok(stored.unwrap_or(true))
}

/// Write the per-agent exports this choice produces.
///
/// Called by `write_agent_files` and by `set` above. Only subscription agents are
/// written here: a gateway agent's base URL is the model router's, which package
/// R05 owns. A sandbox that is not running has no container to write into, and the
/// files are written when it next runs.
pub async fn apply_for(
    ctx: &ServiceContext,
    environment_id: Uuid,
    sandbox_id: Uuid,
) -> Result<(), ApiError> {
    let sandbox = load_sandbox_by_environment(ctx, environment_id, sandbox_id).await?;
    if sandbox.status != SandboxStatus::Running {
        return Ok(());
    }
    let via = subscription_via_accounting(ctx, environment_id, sandbox_id).await?;
    let proxy = provider_service::accounting_proxy_url();
    for agent in subscription_agents(ctx, environment_id, sandbox_id).await {
        let routing = subscription_exports(agent, &sandbox.name, proxy.as_deref(), via);
        agent_launch_service::write_agent_exports(
            ctx,
            &sandbox.name,
            agent,
            &routing.exports,
            routing.unset_base,
        )
        .await?;
    }
    Ok(())
}

/// What one subscription agent's environment file contains.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SubscriptionRouting {
    /// The variables the launcher exports before it execs the agent.
    exports: BTreeMap<String, String>,
    /// Whether the launcher must unset the model base URLs as well.
    unset_base: bool,
}

/// The exports of one agent in subscription mode.
///
/// Claude Code is the only agent with a proven pass-through base URL: its own
/// token is an `authorization` header, which the accounting proxy forwards
/// unchanged. Codex and OpenCode keep the direct connection, so their file only
/// says "unset the base URLs" — the same thing the launcher did before this switch
/// existed. A deployment without an accounting proxy URL has nowhere to route to
/// and is treated as switched off.
fn subscription_exports(
    agent: AgentKind,
    sandbox_name: &str,
    proxy_url: Option<&str>,
    via_accounting: bool,
) -> SubscriptionRouting {
    let mut exports = BTreeMap::new();
    let proxy = proxy_url
        .map(|value| value.trim().trim_end_matches('/'))
        .filter(|value| !value.is_empty());
    if agent == AgentKind::Claude {
        if let Some(proxy) = proxy.filter(|_| via_accounting) {
            exports.insert(
                "ANTHROPIC_BASE_URL".to_string(),
                format!("{proxy}/s/{sandbox_name}/u/https/{ANTHROPIC_API_HOST}"),
            );
            return SubscriptionRouting {
                exports,
                unset_base: false,
            };
        }
    }
    SubscriptionRouting {
        exports,
        unset_base: true,
    }
}

/// The switchable agents of a sandbox that are in subscription mode.
///
/// A read failure yields no agents: the caller only uses this to decide whom to
/// restart or whose exports to write, and a mode change must not fail on work
/// that would not have happened anyway.
async fn subscription_agents(
    ctx: &ServiceContext,
    environment_id: Uuid,
    sandbox_id: Uuid,
) -> Vec<AgentKind> {
    match agent_auth_service::modes_for(ctx, environment_id, sandbox_id).await {
        Ok(modes) => modes
            .into_iter()
            .filter(|(_, mode)| *mode == AgentAuthMode::Subscription)
            .map(|(agent, _)| agent)
            .collect(),
        Err(error) => {
            tracing::debug!(code = error.code.0, "agent modes unavailable");
            Vec::new()
        }
    }
}

/// The stored flag of the caller's sandbox, without the default.
async fn read_stored(
    ctx: &ServiceContext,
    principal: &Principal,
    sandbox_id: Uuid,
) -> Result<Option<bool>, ApiError> {
    let mut scope = TenantScope::begin_for(&ctx.pool, principal)
        .await
        .map_err(ApiError::from)?;
    let stored = routing_store::get(&mut scope, sandbox_id)
        .await
        .map_err(ApiError::from)?;
    scope.commit().await.map_err(ApiError::from)?;
    Ok(stored)
}

/// The sandbox of the caller's environment, read under row-level security.
async fn load_sandbox(
    ctx: &ServiceContext,
    principal: &Principal,
    sandbox_id: Uuid,
) -> Result<Sandbox, ApiError> {
    let mut scope = TenantScope::begin_for(&ctx.pool, principal)
        .await
        .map_err(ApiError::from)?;
    let sandbox = sandbox_store::get(&mut scope, sandbox_id)
        .await
        .map_err(ApiError::from)?;
    scope.commit().await.map_err(ApiError::from)?;
    Ok(sandbox)
}

/// The sandbox of one environment, for the paths that carry no principal.
async fn load_sandbox_by_environment(
    ctx: &ServiceContext,
    environment_id: Uuid,
    sandbox_id: Uuid,
) -> Result<Sandbox, ApiError> {
    let mut scope = TenantScope::begin(&ctx.pool, environment_id)
        .await
        .map_err(ApiError::from)?;
    let sandbox = sandbox_store::get(&mut scope, sandbox_id)
        .await
        .map_err(ApiError::from)?;
    scope.commit().await.map_err(ApiError::from)?;
    Ok(sandbox)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A proxy URL as the deployment sets it, with a trailing slash.
    fn proxy() -> Option<&'static str> {
        Some("http://host.openshell.internal:18099/")
    }

    #[test]
    fn a_routed_subscription_agent_keeps_its_own_login_and_gets_a_base_url() {
        let routing = subscription_exports(AgentKind::Claude, "t-abc", proxy(), true);
        assert_eq!(
            routing.exports.get("ANTHROPIC_BASE_URL").map(String::as_str),
            Some("http://host.openshell.internal:18099/s/t-abc/u/https/api.anthropic.com")
        );
        assert!(
            !routing.unset_base,
            "the base URL must survive the launcher's env -u"
        );
        assert!(
            !routing.exports.contains_key("ANTHROPIC_AUTH_TOKEN"),
            "the agent's own login is what authenticates"
        );
    }

    #[test]
    fn a_switched_off_sandbox_goes_direct() {
        let routing = subscription_exports(AgentKind::Claude, "t-abc", proxy(), false);
        assert!(routing.exports.is_empty());
        assert!(routing.unset_base, "no base URL means the direct connection");
    }

    #[test]
    fn without_a_proxy_url_the_switch_has_nothing_to_do() {
        let routing = subscription_exports(AgentKind::Claude, "t-abc", None, true);
        assert!(routing.exports.is_empty());
        assert!(routing.unset_base);
    }

    #[test]
    fn codex_and_opencode_stay_direct() {
        for agent in [AgentKind::Codex, AgentKind::Opencode] {
            let routing = subscription_exports(agent, "t-abc", proxy(), true);
            assert!(routing.exports.is_empty(), "{}", agent.as_str());
            assert!(routing.unset_base, "{}", agent.as_str());
        }
    }
}
