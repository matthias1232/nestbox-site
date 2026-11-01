//! The content-privacy reads against a real database (package P01).
//!
//! These prove what a pure function cannot: that the incident list filters
//! across sandboxes without a `sandbox_id`, that the action filter can name both
//! what happened (`blocked`) and what the policy would have done
//! (`configured_action`), that the keyset cursor pages without repeating a row,
//! that an incident remembers its request, conversation and direction, and that
//! a body above the policy's cap is refused with `privacy.too_large` instead of
//! being inspected anyway.
//!
//! The suite owns `nestbox_rf_p01`, so it can run next to the other suites
//! without any of them dropping another's schema:
//!
//!   createdb -h /tmp/opencode/pgtest -p 55432 nestbox_rf_p01
//!   export TEST_DATABASE_URL='postgres://core@localhost:55432/nestbox_rf_p01?host=/tmp/opencode/pgtest'
//!   cargo test --test privacy_more -- --test-threads=1

use std::str::FromStr;
use std::sync::Arc;

use sqlx::postgres::PgConnectOptions;
use sqlx::PgPool;
use tokio::sync::OnceCell;
use uuid::Uuid;

use nestbox_control_api::domain::auth::{CredentialSource, Principal, Role};
use nestbox_control_api::domain::privacy::PrivacyUpdate;
use nestbox_control_api::runtime::fake::FakeRuntime;
use nestbox_control_api::services::privacy_service::{
    self, Direction, IncidentQuery, InspectInput,
};
use nestbox_control_api::services::ServiceContext;

/// The database this suite owns.
const DATABASE: &str = "nestbox_rf_p01";

/// The seeded administrator, which every audit trail foreign key accepts.
const ADMIN: &str = "00000000-0000-0000-0000-000000000005";

static READY: OnceCell<bool> = OnceCell::const_new();

/// Create the suite's database once per process, then migrate it.
async fn ready() -> bool {
    *READY
        .get_or_init(|| async {
            let Ok(url) = std::env::var("TEST_DATABASE_URL") else {
                return false;
            };
            let Ok(options) = PgConnectOptions::from_str(&url) else {
                return false;
            };
            let Ok(maintenance) =
                sqlx::PgPool::connect_with(options.clone().database("postgres")).await
            else {
                return false;
            };
            let setup = async {
                sqlx::query(
                    "DO $$BEGIN
                        IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'nestbox_app') THEN
                            CREATE ROLE nestbox_app LOGIN;
                        END IF;
                    END$$",
                )
                .execute(&maintenance)
                .await?;
                sqlx::query(&format!("DROP DATABASE IF EXISTS {DATABASE} WITH (FORCE)"))
                    .execute(&maintenance)
                    .await?;
                sqlx::query(&format!("CREATE DATABASE {DATABASE}"))
                    .execute(&maintenance)
                    .await?;

                let pool = sqlx::PgPool::connect_with(options.database(DATABASE)).await?;
                sqlx::query("GRANT USAGE, CREATE ON SCHEMA public TO nestbox_app")
                    .execute(&pool)
                    .await?;
                sqlx::migrate!("./migrations").run(&pool).await?;
                Ok::<(), sqlx::Error>(())
            }
            .await;
            setup.is_ok()
        })
        .await
}

async fn pool() -> Option<PgPool> {
    if !ready().await {
        return None;
    }
    let url = std::env::var("TEST_DATABASE_URL").ok()?;
    let options = PgConnectOptions::from_str(&url).ok()?;
    sqlx::PgPool::connect_with(options.database(DATABASE)).await.ok()
}

fn principal(environment_id: Uuid) -> Principal {
    Principal {
        user_id: Uuid::parse_str(ADMIN).expect("a uuid"),
        environment_id,
        role: Role::Admin,
        display_name: "Test administrator".into(),
        via: CredentialSource::Token,
    }
}

fn context(pool: &PgPool, runtime: &Arc<FakeRuntime>) -> ServiceContext {
    ServiceContext::new(
        pool.clone(),
        runtime.clone(),
        Arc::new(nestbox_control_api::events::bus::LocalBus::new()),
        std::path::PathBuf::from("/tmp/opencode"),
    )
}

async fn default_environment(pool: &PgPool) -> Uuid {
    sqlx::query_scalar("SELECT id FROM environments WHERE slug = 'default'")
        .fetch_one(pool)
        .await
        .expect("the default environment is seeded")
}

async fn cluster(pool: &PgPool, environment_id: Uuid, name: &str) -> Uuid {
    sqlx::query_scalar(
        "INSERT INTO clusters (environment_id, name, slug) VALUES ($1, $2, $2) RETURNING id",
    )
    .bind(environment_id)
    .bind(name)
    .fetch_one(pool)
    .await
    .expect("insert cluster")
}

async fn node(pool: &PgPool, name: &str) -> Uuid {
    sqlx::query_scalar("INSERT INTO nodes (name, display_name) VALUES ($1, $1) RETURNING id")
        .bind(name)
        .fetch_one(pool)
        .await
        .expect("insert node")
}

async fn sandbox(
    pool: &PgPool,
    environment_id: Uuid,
    cluster_id: Uuid,
    node_id: Uuid,
    name: &str,
) -> Uuid {
    sqlx::query_scalar(
        "INSERT INTO sandboxes
            (environment_id, cluster_id, node_id, name, pack_key, image, spec, status)
         VALUES ($1, $2, $3, $4, 'ubuntu-dev', 'ghcr.io/nestbox/ubuntu-dev@sha256:abc', '{}', 'running')
         RETURNING id",
    )
    .bind(environment_id)
    .bind(cluster_id)
    .bind(node_id)
    .bind(name)
    .fetch_one(pool)
    .await
    .expect("insert sandbox")
}

/// Two sandboxes of one environment, which is what "across the environment"
/// needs.
async fn two_sandboxes(pool: &PgPool, prefix: &str) -> (Uuid, Uuid, Uuid) {
    let environment_id = default_environment(pool).await;
    let cluster_id = cluster(pool, environment_id, &format!("c-{prefix}")).await;
    let node_id = node(pool, &format!("n-{prefix}")).await;
    let left = sandbox(pool, environment_id, cluster_id, node_id, &format!("{prefix}-a")).await;
    let right = sandbox(pool, environment_id, cluster_id, node_id, &format!("{prefix}-b")).await;
    (environment_id, left, right)
}

/// Inspect one text inside one sandbox, the way the proxy does.
async fn inspect(
    ctx: &ServiceContext,
    who: &Principal,
    sandbox_id: Uuid,
    content: &str,
    request_id: &str,
) -> Result<privacy_service::InspectResult, nestbox_control_api::error::ApiError> {
    let mut input = InspectInput::new(sandbox_id, Direction::Outbound, content);
    input.destination = Some("api.anthropic.com");
    input.request_id = Some(request_id);
    input.conversation = Some("conv-1");
    privacy_service::inspect(ctx, who, input).await
}

#[tokio::test]
async fn the_incident_list_spans_sandboxes_and_filters_by_action() {
    let Some(pool) = pool().await else {
        eprintln!("skipping: TEST_DATABASE_URL is not set");
        return;
    };
    let runtime = Arc::new(FakeRuntime::new());
    let ctx = context(&pool, &runtime);
    let (environment_id, left, right) = two_sandboxes(&pool, "p01-list").await;
    let who = principal(environment_id);

    // A blocked secret in one sandbox, a replaced email in the other, both with
    // the default strict policy (no settings row was ever saved).
    let blocked = inspect(&ctx, &who, left, "password=hunter2", "req-block").await;
    assert!(blocked.is_ok(), "inspect must succeed: {blocked:?}");
    let blocked = blocked.expect("a decision");
    assert!(!blocked.permitted);
    assert_eq!(blocked.action, "blocked");

    let replaced = inspect(&ctx, &who, right, "mail ada@example.com now", "req-replace").await;
    assert!(replaced.is_ok(), "inspect must succeed: {replaced:?}");
    let replaced = replaced.expect("a decision");
    assert!(replaced.permitted);
    assert_eq!(replaced.action, "replaced");
    assert!(!replaced.transformed_content.contains("ada@example.com"));

    // No sandbox_id: both sandboxes' rows come back.
    let all = privacy_service::incidents(
        &ctx,
        &who,
        IncidentQuery {
            sandbox_id: None,
            ..IncidentQuery::default()
        },
        None,
        100,
    )
    .await
    .expect("the environment list");
    assert!(
        all.items.len() >= 2,
        "the environment list must span sandboxes, got {:?}",
        all.items.len()
    );
    let sandboxes: std::collections::HashSet<Uuid> =
        all.items.iter().map(|row| row.sandbox_id).collect();
    assert!(sandboxes.contains(&left));
    assert!(sandboxes.contains(&right));
    let named = all
        .items
        .iter()
        .find(|row| row.sandbox_id == left)
        .expect("the blocked row");
    assert!(named.sandbox_name.is_some(), "the list names the sandbox");
    assert_eq!(named.request_id.as_deref(), Some("req-block"));
    assert_eq!(named.conversation.as_deref(), Some("conv-1"));
    assert_eq!(named.direction.as_deref(), Some("outbound"));
    assert_eq!(named.node_id, Some(node_id_of(&pool, left).await));
    assert_eq!(named.configured_action.as_deref(), Some("block"));
    assert_eq!(named.replacement.as_deref().map(|value| value.is_empty()), Some(false));

    // The action filter, both columns of it.
    let only_blocked = privacy_service::incidents(
        &ctx,
        &who,
        IncidentQuery {
            sandbox_id: None,
            action: Some("blocked".to_string()),
            ..IncidentQuery::default()
        },
        None,
        100,
    )
    .await
    .expect("the filtered list");
    assert!(!only_blocked.items.is_empty());
    assert!(only_blocked
        .items
        .iter()
        .all(|row| row.action.as_str() == "blocked"));

    let only_replaced = privacy_service::incidents(
        &ctx,
        &who,
        IncidentQuery {
            sandbox_id: None,
            action: Some("replaced".to_string()),
            ..IncidentQuery::default()
        },
        None,
        100,
    )
    .await
    .expect("the filtered list");
    assert!(!only_replaced.items.is_empty());
    assert!(only_replaced
        .items
        .iter()
        .all(|row| row.action.as_str() == "replaced"));

    // `would_replace` names the configured column, and strict mode waived
    // nothing, so it must not return the replaced rows.
    let would_replace = privacy_service::incidents(
        &ctx,
        &who,
        IncidentQuery {
            sandbox_id: None,
            action: Some("would_replace".to_string()),
            ..IncidentQuery::default()
        },
        None,
        100,
    )
    .await
    .expect("the filtered list");
    assert!(would_replace.items.is_empty());

    // One sandbox only.
    let one = privacy_service::incidents(
        &ctx,
        &who,
        IncidentQuery {
            sandbox_id: Some(right),
            ..IncidentQuery::default()
        },
        None,
        100,
    )
    .await
    .expect("one sandbox's list");
    assert!(one.items.iter().all(|row| row.sandbox_id == right));
}

/// The node a sandbox runs on, which the incident copies at insert time.
async fn node_id_of(pool: &PgPool, sandbox_id: Uuid) -> Uuid {
    sqlx::query_scalar("SELECT node_id FROM sandboxes WHERE id = $1")
        .bind(sandbox_id)
        .fetch_one(pool)
        .await
        .expect("the sandbox's node")
}

#[tokio::test]
async fn observe_records_what_the_policy_would_have_done() {
    let Some(pool) = pool().await else {
        eprintln!("skipping: TEST_DATABASE_URL is not set");
        return;
    };
    let runtime = Arc::new(FakeRuntime::new());
    let ctx = context(&pool, &runtime);
    let (environment_id, sandbox_id, _other) = two_sandboxes(&pool, "p01-observe").await;
    let who = principal(environment_id);

    // Observe is a stored policy, so it is saved the way the screen saves it.
    let update = PrivacyUpdate {
        mode: nestbox_control_api::domain::privacy::PrivacyMode::Observe,
        retention_days: 30,
        ..PrivacyUpdate::default()
    };
    // The sandbox's own row, so the policy of one test cannot change what
    // another test's sandbox sees.
    privacy_service::set_settings(&ctx, &who, Some(sandbox_id), update)
        .await
        .expect("save the observe policy");

    let decision = inspect(&ctx, &who, sandbox_id, "password=hunter2", "req-observe").await
        .expect("inspect");
    assert!(decision.permitted, "observe never refuses");
    assert_eq!(decision.action, "allowed");
    assert_eq!(decision.policy.mode, "observe");
    let finding = decision.findings.first().expect("one finding");
    assert_eq!(finding.detector, "credentials");
    assert_eq!(finding.action, "allowed");
    assert_eq!(finding.configured_action, "block");

    let rows = privacy_service::incidents(
        &ctx,
        &who,
        IncidentQuery {
            sandbox_id: Some(sandbox_id),
            action: Some("would_block".to_string()),
            ..IncidentQuery::default()
        },
        None,
        100,
    )
    .await
    .expect("the would_block filter");
    let row = rows.items.first().expect("the waived block");
    assert_eq!(row.action.as_str(), "allowed");
    assert_eq!(row.configured_action.as_deref(), Some("block"));
    assert!(row.cloud_delivery, "observe records the pass-through");
}

#[tokio::test]
async fn the_cursor_pages_without_repeating_a_row() {
    let Some(pool) = pool().await else {
        eprintln!("skipping: TEST_DATABASE_URL is not set");
        return;
    };
    let runtime = Arc::new(FakeRuntime::new());
    let ctx = context(&pool, &runtime);
    let (environment_id, sandbox_id, _other) = two_sandboxes(&pool, "p01-cursor").await;
    let who = principal(environment_id);

    for index in 0..5 {
        let text = format!("mail user{index}@example.com now");
        inspect(&ctx, &who, sandbox_id, &text, &format!("req-{index}"))
            .await
            .expect("inspect");
    }

    let query = IncidentQuery {
        sandbox_id: Some(sandbox_id),
        ..IncidentQuery::default()
    };
    let first = privacy_service::incidents(&ctx, &who, query.clone(), None, 2)
        .await
        .expect("the first page");
    assert_eq!(first.items.len(), 2);
    let cursor = first.next_cursor.expect("a next page");

    let second = privacy_service::incidents(&ctx, &who, query.clone(), Some(cursor.clone()), 2)
        .await
        .expect("the second page");
    assert_eq!(second.items.len(), 2);
    let first_ids: std::collections::HashSet<Uuid> =
        first.items.iter().map(|row| row.id).collect();
    assert!(
        second.items.iter().all(|row| !first_ids.contains(&row.id)),
        "a page must not repeat a row"
    );

    let third = privacy_service::incidents(&ctx, &who, query, second.next_cursor, 2)
        .await
        .expect("the third page");
    assert_eq!(third.items.len(), 1);
    assert!(third.next_cursor.is_none(), "the last page has no cursor");
}

#[tokio::test]
async fn a_body_above_the_policy_cap_is_a_413() {
    let Some(pool) = pool().await else {
        eprintln!("skipping: TEST_DATABASE_URL is not set");
        return;
    };
    let runtime = Arc::new(FakeRuntime::new());
    let ctx = context(&pool, &runtime);
    let (environment_id, sandbox_id, _other) = two_sandboxes(&pool, "p01-size").await;
    let who = principal(environment_id);

    // The narrowest cap the settings accept, so the test body stays small.
    let update = PrivacyUpdate {
        max_inspect_bytes: nestbox_control_api::domain::privacy::MIN_INSPECT_BYTES,
        ..PrivacyUpdate::default()
    };
    privacy_service::set_settings(&ctx, &who, Some(sandbox_id), update)
        .await
        .expect("save the cap");

    let too_large = "a".repeat(nestbox_control_api::domain::privacy::MIN_INSPECT_BYTES as usize + 1);
    let error = inspect(&ctx, &who, sandbox_id, &too_large, "req-large")
        .await
        .expect_err("a body above the cap is refused");
    assert_eq!(error.status, axum::http::StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(error.code.0, "privacy.too_large");

    // Exactly at the cap is inspected, so the boundary is the cap and not one
    // byte below it.
    let at_cap = "a".repeat(nestbox_control_api::domain::privacy::MIN_INSPECT_BYTES as usize);
    inspect(&ctx, &who, sandbox_id, &at_cap, "req-at-cap")
        .await
        .expect("a body at the cap is inspected");
}

#[tokio::test]
async fn the_summary_counts_what_happened_and_what_it_would_have_done() {
    let Some(pool) = pool().await else {
        eprintln!("skipping: TEST_DATABASE_URL is not set");
        return;
    };
    let runtime = Arc::new(FakeRuntime::new());
    let ctx = context(&pool, &runtime);
    let (environment_id, sandbox_id, _other) = two_sandboxes(&pool, "p01-summary").await;
    let who = principal(environment_id);

    inspect(&ctx, &who, sandbox_id, "password=hunter2", "req-s1")
        .await
        .expect("inspect a credential");
    inspect(&ctx, &who, sandbox_id, "mail ada@example.net now", "req-s2")
        .await
        .expect("inspect an email");

    let summary = privacy_service::summary(
        &ctx,
        &who,
        IncidentQuery {
            sandbox_id: Some(sandbox_id),
            ..IncidentQuery::default()
        },
    )
    .await
    .expect("the summary");
    assert!(summary["blocked"].as_i64().unwrap_or(0) >= 1);
    assert!(summary["replaced"].as_i64().unwrap_or(0) >= 1);
    assert!(summary["by_detector"]["credentials"].as_i64().unwrap_or(0) >= 1);
    assert!(summary["last_at"].is_string(), "the newest incident's time");

    // An export never carries the value, only the mask and the replacement.
    let rows = privacy_service::incidents_for_export(
        &ctx,
        &who,
        IncidentQuery {
            sandbox_id: Some(sandbox_id),
            ..IncidentQuery::default()
        },
    )
    .await
    .expect("the export rows");
    let csv = nestbox_control_api::services::privacy_report_service::incidents_to_csv(&rows);
    assert!(csv.lines().next().unwrap_or_default().starts_with("id,created_at"));
    assert!(!csv.contains("hunter2"));
    assert!(!csv.contains("ada@example.net"));
}
