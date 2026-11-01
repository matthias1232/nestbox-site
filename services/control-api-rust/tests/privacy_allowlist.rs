//! The DLP allowlist against a real database (ADR 0062).
//!
//! These prove what a pure function cannot: that an incident becomes an
//! allowlist row whose pair the inspection path then sees, that an environment
//! entry applies to every sandbox while a sandbox entry does not, that a bounded
//! allow carries an expiry, and that the permission and secret-detector rules
//! refuse before anything is written.
//!
//! The suite owns `nestbox_rf_p04`, so it can run next to the other database
//! suites without any of them dropping another's schema:
//!
//!   createdb -h /tmp/opencode/pgtest -p 55432 nestbox_rf_p04
//!   export TEST_DATABASE_URL='postgres://core@localhost:55432/nestbox_rf_p04?host=/tmp/opencode/pgtest'
//!   cargo test --test privacy_allowlist -- --test-threads=1

use std::str::FromStr;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use serde_json::json;
use sqlx::postgres::PgConnectOptions;
use sqlx::PgPool;
use tokio::sync::OnceCell;
use uuid::Uuid;

use nestbox_control_api::domain::auth::{CredentialSource, Principal, Role};
use nestbox_control_api::runtime::fake::FakeRuntime;
use nestbox_control_api::services::privacy_allowlist_service::{self, AllowRequest};
use nestbox_control_api::services::ServiceContext;

/// The database this suite owns.
const DATABASE: &str = "nestbox_rf_p04";

/// The seeded administrator, which every audit and `created_by` foreign key accepts.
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

fn principal(environment_id: Uuid, role: Role) -> Principal {
    Principal {
        user_id: Uuid::parse_str(ADMIN).expect("a uuid"),
        environment_id,
        role,
        display_name: "Test caller".into(),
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

/// A cluster, a node and one running sandbox, named after the test that needs it.
async fn fixture(pool: &PgPool, tag: &str) -> (Uuid, Uuid) {
    let environment_id = default_environment(pool).await;
    let cluster_id: Uuid = sqlx::query_scalar(
        "INSERT INTO clusters (environment_id, name, slug) VALUES ($1, $2, $2) RETURNING id",
    )
    .bind(environment_id)
    .bind(tag)
    .fetch_one(pool)
    .await
    .expect("insert cluster");
    let node_id: Uuid =
        sqlx::query_scalar("INSERT INTO nodes (name, display_name) VALUES ($1, $1) RETURNING id")
            .bind(tag)
            .fetch_one(pool)
            .await
            .expect("insert node");
    let sandbox_id: Uuid = sqlx::query_scalar(
        "INSERT INTO sandboxes
            (environment_id, cluster_id, node_id, name, pack_key, image, spec, status)
         VALUES ($1, $2, $3, $4, 'ubuntu-dev',
                 'ghcr.io/nestbox/ubuntu-dev@sha256:abc', '{}', 'running')
         RETURNING id",
    )
    .bind(environment_id)
    .bind(cluster_id)
    .bind(node_id)
    .bind(tag)
    .fetch_one(pool)
    .await
    .expect("insert sandbox");
    (environment_id, sandbox_id)
}

/// Write one incident the way the inspection path does: a masked excerpt and a
/// fingerprint, never the value.
async fn incident(pool: &PgPool, environment_id: Uuid, sandbox_id: Uuid, detector: &str, fingerprint: &str) -> Uuid {
    sqlx::query_scalar(
        "INSERT INTO privacy_incidents
            (environment_id, sandbox_id, detector, action, severity, masked_value,
             value_fingerprint, destination, cloud_delivery)
         VALUES ($1, $2, $3, 'blocked', 'warning', 'a***z', $4, 'api.example.com', true)
         RETURNING id",
    )
    .bind(environment_id)
    .bind(sandbox_id)
    .bind(detector)
    .bind(fingerprint)
    .fetch_one(pool)
    .await
    .expect("insert incident")
}

/// A valid lowercase SHA-256 digest whose digits make it easy to tell apart.
fn fingerprint(marker: char) -> String {
    marker.to_string().repeat(64)
}

fn body(sandbox_id: Option<Uuid>, detector: &str, fingerprint: &str) -> AllowRequest {
    AllowRequest {
        sandbox_id,
        detector: detector.to_string(),
        value_fingerprint: fingerprint.to_string(),
        destination: None,
        reason: "Reviewed with the sandbox owner".to_string(),
        expires_at: None,
    }
}

#[tokio::test]
async fn an_incident_can_be_allowed_for_its_own_sandbox() {
    let Some(pool) = pool().await else {
        eprintln!("skipping: TEST_DATABASE_URL is not set");
        return;
    };
    let runtime = Arc::new(FakeRuntime::new());
    let ctx = context(&pool, &runtime);
    let (environment_id, sandbox_id) = fixture(&pool, "rf-p04-incident").await;
    let found = fingerprint('1');
    let incident_id = incident(&pool, environment_id, sandbox_id, "email_addresses", &found).await;
    let admin = principal(environment_id, Role::Admin);

    let created = privacy_allowlist_service::allow_incident(
        &ctx,
        &admin,
        incident_id,
        "sandbox",
        None,
    )
    .await
    .expect("the administrator allows the finding");

    assert_eq!(created["sandbox_id"], json!(sandbox_id));
    assert_eq!(created["detector"], json!("email_addresses"));
    assert_eq!(created["value_fingerprint"], json!(found));
    assert_eq!(created["expires_at"], json!(null));
    assert!(
        created["reason"].as_str().unwrap_or_default().starts_with("Allowed from incident "),
        "the reason should name the incident: {created}"
    );

    let pairs = privacy_allowlist_service::allowed(&ctx, environment_id, Some(sandbox_id))
        .await
        .expect("the pairs are readable");
    assert!(
        pairs.contains(&("email_addresses".to_string(), found.clone())),
        "the inspection path must now see the pair"
    );

    // A sandbox entry is not an environment entry: another sandbox still blocks.
    let other_pairs = privacy_allowlist_service::allowed(&ctx, environment_id, None)
        .await
        .expect("the environment pairs are readable");
    assert!(
        !other_pairs.contains(&("email_addresses".to_string(), found)),
        "a sandbox allow must not become an environment allow"
    );

    let listed = privacy_allowlist_service::list(&ctx, &admin, Some(sandbox_id))
        .await
        .expect("the allowlist is readable");
    let items = listed["items"].as_array().cloned().unwrap_or_default();
    // The sandbox's own entries, filtered here so an environment entry another
    // test left behind cannot make this assertion depend on test order.
    let own: Vec<serde_json::Value> = items
        .into_iter()
        .filter(|item| item["sandbox_id"] == json!(sandbox_id))
        .collect();
    assert_eq!(own.len(), 1, "exactly the entry we created: {listed}");
    assert_eq!(own[0]["id"], created["id"]);
}

#[tokio::test]
async fn a_bounded_allow_carries_an_expiry() {
    let Some(pool) = pool().await else {
        eprintln!("skipping: TEST_DATABASE_URL is not set");
        return;
    };
    let runtime = Arc::new(FakeRuntime::new());
    let ctx = context(&pool, &runtime);
    let (environment_id, sandbox_id) = fixture(&pool, "rf-p04-expiry").await;
    let found = fingerprint('2');
    let incident_id = incident(&pool, environment_id, sandbox_id, "phone_numbers", &found).await;
    let admin = principal(environment_id, Role::Admin);

    let created =
        privacy_allowlist_service::allow_incident(&ctx, &admin, incident_id, "sandbox", Some(5))
            .await
            .expect("a five-minute allow is accepted");
    assert_ne!(created["expires_at"], json!(null), "an expiry is stored");

    // The stored row, read directly: the expiry is in the future and inside the
    // window we asked for.
    let expires_at: Option<DateTime<Utc>> =
        sqlx::query_scalar("SELECT expires_at FROM privacy_allowlist WHERE id = $1")
            .bind(Uuid::parse_str(created["id"].as_str().unwrap_or_default()).expect("an id"))
            .fetch_one(&pool)
            .await
            .expect("the row exists");
    let expires_at = expires_at.expect("a bounded allow has an expiry");
    let now = Utc::now();
    assert!(expires_at > now, "the expiry is in the future");
    assert!(
        expires_at < now + chrono::Duration::minutes(6),
        "the expiry respects the requested window"
    );

    // An expired pair must not be honoured. Proving the filter without waiting
    // five minutes: push the row into the past and read the pairs again.
    sqlx::query("UPDATE privacy_allowlist SET expires_at = now() - interval '1 minute' WHERE id = $1")
        .bind(Uuid::parse_str(created["id"].as_str().unwrap_or_default()).expect("an id"))
        .execute(&pool)
        .await
        .expect("the expiry is moved into the past");
    let pairs = privacy_allowlist_service::allowed(&ctx, environment_id, Some(sandbox_id))
        .await
        .expect("the pairs are readable");
    assert!(
        !pairs.contains(&("phone_numbers".to_string(), found)),
        "an expired entry no longer applies"
    );
}

#[tokio::test]
async fn an_environment_entry_applies_to_every_sandbox_until_it_is_removed() {
    let Some(pool) = pool().await else {
        eprintln!("skipping: TEST_DATABASE_URL is not set");
        return;
    };
    let runtime = Arc::new(FakeRuntime::new());
    let ctx = context(&pool, &runtime);
    let (environment_id, sandbox_id) = fixture(&pool, "rf-p04-env").await;
    let admin = principal(environment_id, Role::Admin);
    let found = fingerprint('3');

    let created = privacy_allowlist_service::create(
        &ctx,
        &admin,
        body(None, "email_addresses", &found),
    )
    .await
    .expect("an environment entry is accepted");
    assert_eq!(created["sandbox_id"], json!(null));

    let pairs = privacy_allowlist_service::allowed(&ctx, environment_id, Some(sandbox_id))
        .await
        .expect("the pairs are readable");
    assert!(
        pairs.contains(&("email_addresses".to_string(), found.clone())),
        "an environment entry reaches a sandbox"
    );

    let id = Uuid::parse_str(created["id"].as_str().unwrap_or_default()).expect("an id");
    privacy_allowlist_service::remove(&ctx, &admin, id)
        .await
        .expect("the entry is removed");
    let after = privacy_allowlist_service::allowed(&ctx, environment_id, Some(sandbox_id))
        .await
        .expect("the pairs are readable");
    assert!(!after.contains(&("email_addresses".to_string(), found)));

    let second = privacy_allowlist_service::remove(&ctx, &admin, id).await;
    assert_eq!(
        second.err().map(|error| error.status),
        Some(axum::http::StatusCode::NOT_FOUND),
        "a second removal is a 404, not silence"
    );
}

#[tokio::test]
async fn a_caller_without_the_permission_is_refused() {
    let Some(pool) = pool().await else {
        eprintln!("skipping: TEST_DATABASE_URL is not set");
        return;
    };
    let runtime = Arc::new(FakeRuntime::new());
    let ctx = context(&pool, &runtime);
    let (environment_id, sandbox_id) = fixture(&pool, "rf-p04-perm").await;
    let viewer = principal(environment_id, Role::Viewer);
    let found = fingerprint('4');

    let refused = privacy_allowlist_service::create(
        &ctx,
        &viewer,
        body(Some(sandbox_id), "email_addresses", &found),
    )
    .await;
    assert_eq!(
        refused.err().map(|error| error.status),
        Some(axum::http::StatusCode::FORBIDDEN),
        "a viewer may not write the allowlist"
    );

    let refused = privacy_allowlist_service::create(
        &ctx,
        &viewer,
        body(None, "email_addresses", &found),
    )
    .await;
    assert_eq!(
        refused.err().map(|error| error.status),
        Some(axum::http::StatusCode::FORBIDDEN),
        "a viewer may not write an environment entry either"
    );

    let listed = privacy_allowlist_service::list(&ctx, &viewer, Some(sandbox_id)).await;
    assert_eq!(
        listed.err().map(|error| error.status),
        Some(axum::http::StatusCode::FORBIDDEN),
        "a viewer may not list what the environment allows"
    );

    // Nothing was written by the refused calls.
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM privacy_allowlist WHERE sandbox_id = $1")
        .bind(sandbox_id)
        .fetch_one(&pool)
        .await
        .expect("count");
    assert_eq!(rows, 0);
}

#[tokio::test]
async fn a_secret_detector_needs_an_administrator() {
    let Some(pool) = pool().await else {
        eprintln!("skipping: TEST_DATABASE_URL is not set");
        return;
    };
    let runtime = Arc::new(FakeRuntime::new());
    let ctx = context(&pool, &runtime);
    let (environment_id, sandbox_id) = fixture(&pool, "rf-p04-secret").await;
    let operator = principal(environment_id, Role::Operator);
    let admin = principal(environment_id, Role::Admin);
    let found = fingerprint('5');

    let refused = privacy_allowlist_service::create(
        &ctx,
        &operator,
        body(Some(sandbox_id), "credentials", &found),
    )
    .await;
    assert_eq!(
        refused.err().map(|error| error.status),
        Some(axum::http::StatusCode::FORBIDDEN),
        "an operator may not hide a leaked credential"
    );

    let allowed = privacy_allowlist_service::create(
        &ctx,
        &admin,
        body(Some(sandbox_id), "credentials", &found),
    )
    .await;
    assert!(allowed.is_ok(), "an administrator may: {allowed:?}");

    // The same rule on the one-click path.
    let incident_id = incident(&pool, environment_id, sandbox_id, "api_keys", &fingerprint('6')).await;
    let refused =
        privacy_allowlist_service::allow_incident(&ctx, &operator, incident_id, "sandbox", None)
            .await;
    assert_eq!(
        refused.err().map(|error| error.status),
        Some(axum::http::StatusCode::FORBIDDEN),
        "a secret detector from an incident is refused to an operator too"
    );
}

#[tokio::test]
async fn a_bad_body_is_a_validation_error() {
    let Some(pool) = pool().await else {
        eprintln!("skipping: TEST_DATABASE_URL is not set");
        return;
    };
    let runtime = Arc::new(FakeRuntime::new());
    let ctx = context(&pool, &runtime);
    let (environment_id, sandbox_id) = fixture(&pool, "rf-p04-body").await;
    let admin = principal(environment_id, Role::Admin);

    let unknown_detector = privacy_allowlist_service::create(
        &ctx,
        &admin,
        body(Some(sandbox_id), "passwords", &fingerprint('7')),
    )
    .await;
    assert_eq!(
        unknown_detector.err().map(|error| error.status),
        Some(axum::http::StatusCode::UNPROCESSABLE_ENTITY)
    );

    let mut short_reason = body(Some(sandbox_id), "email_addresses", &fingerprint('8'));
    short_reason.reason = "no".to_string();
    let refused = privacy_allowlist_service::create(&ctx, &admin, short_reason).await;
    assert_eq!(
        refused.err().map(|error| error.status),
        Some(axum::http::StatusCode::UNPROCESSABLE_ENTITY)
    );

    let mut bad_fingerprint = body(Some(sandbox_id), "email_addresses", &fingerprint('9'));
    bad_fingerprint.value_fingerprint = "ABC".to_string();
    let refused = privacy_allowlist_service::create(&ctx, &admin, bad_fingerprint).await;
    assert_eq!(
        refused.err().map(|error| error.status),
        Some(axum::http::StatusCode::UNPROCESSABLE_ENTITY)
    );

    let mut past_expiry = body(Some(sandbox_id), "email_addresses", &fingerprint('a'));
    past_expiry.expires_at = Some(Utc::now() - chrono::Duration::hours(1));
    let refused = privacy_allowlist_service::create(&ctx, &admin, past_expiry).await;
    assert_eq!(
        refused.err().map(|error| error.status),
        Some(axum::http::StatusCode::UNPROCESSABLE_ENTITY)
    );
}
