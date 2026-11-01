# api/ — HTTP

## Purpose

Read the request, check what it claims, delegate to a service, format the answer.

Nothing here contains a rule or a query. That is not stylistic: a handler that
queries the database is a handler that can bypass the tenant scope and the
permission check, and it is the exact shape that dissolved the previous version
of this service.

## Dependencies

- May use: `services`, `domain`, `error`, `security`, `state`
- Must not use: `sqlx::*`, `store::*` directly, `runtime::*` directly

The architecture test enforces the last two.

## Security rules

1. Identity comes from the `Auth` extractor, which is the only place a credential
   is read. CSRF is enforced there too, for session requests only.
2. A handler never trusts a body to name its own environment or actor; both come
   from the principal.
3. A path parameter is parsed into a typed value (`Uuid`) by the extractor, so a
   malformed id is a 400 before any logic runs.
4. An id supplied in a create body is ignored where the database assigns one.

## Files

| File | Routes |
|---|---|
| `mod.rs` | Router composition and layers |
| `principal.rs` | The `Auth` extractor: session, token, CSRF |
| `auth.rs` | Login, logout, identity |
| `system.rs` | Health, readiness, runtime, OpenAPI, environments, audit |
| `sandboxes.rs` | Sandbox list, detail, create (including the optional `gpu_count`), actions, logs, exec, stack membership (`PUT /sandboxes/{id}/stack`) |
| `sandboxes_settings.rs` | A sandbox's supervisor settings: read the thresholds, write them back |
| `policies.rs` | Policies (with the kind derived from their sections), the revision history, rules, drafts, traffic windows, the egress mode switch (a `trust_ca_ref` is refused: the appliance CA is always mounted), and the node-token egress check (`feat/policy-decider`) |
| `telemetry.rs` | History, facets, ingest, and the node-token batch from an egress proxy |
| `events.rs` | SSE streams |
| `cluster.rs` | Gateways, supervisors |
| `providers.rs` | Provider profiles, probe |
| `models.rs` | Catalog per node with filters, per-node hardware, facets, requirements, installs with reservations, editing an install (`PATCH /models/{key}/install`), sync |
| `nodes.rs` | Nodes with budget and sandbox count, one node, its sandboxes, display rename, probe through the runner |
| `packs.rs` | Baselines, agent packs, tool catalog with `?baseline=` resolution, and the live package catalogue |
| `recipes.rs` | Recipe CRUD, build, instantiate, apply-template (`feat/recipes-build`) |
| `image_templates.rs` | Image templates: list, default, create, read, replace, delete |
| `persistent_roots.rs` | Roots, mount, dismount, usage |
| `sandbox_agents.rs` | Agents inside a sandbox: list, add, remove with `keep_persistent` |
| `jobs.rs` | Jobs, schedules |
| `metrics.rs` | Resource history, node sample ingest, process table |
| `inventory.rs` | Snapshot and refresh |
| `stack.rs` | `GET /sandboxes/{id}/stack-topology`, `GET /system/components`, component logs |
| `access.rs` | SSH key, one-time download, rotation, ports, sessions, `GET /sandboxes/{id}/connect`, `PUT /nodes/{id}/endpoint` (`feat/sandbox-access`) |
| `traffic.rs` | Traffic rows for one sandbox and for the whole environment, the denied-destination decisions view, one body, map edges, effective policies, MCP calls (`feat/live-traffic`) |
| `mcp.rs` | MCP registry and sandbox attachments, and the discovery trigger |
| `media.rs` | Media settings, a sandbox's choice, renders and assets, and the media-token bridge |
| `sandboxes_terminal.rs` | The terminal WebSocket and the stored tab list a reload reopens (`feat/terminal`) |
| `topology.rs` | The cluster graph and its live edges (`feat/live-traffic`) |
| `privacy.rs` | Content privacy: the policy and the detector catalogue, a filter test, the incident list (optional sandbox, filters, cursor), the admin purge |
| `privacy_report.rs` | The incident export (CSV or JSON, never the plaintext) and the summary counts |

The Admin Center's read endpoints (`traffic.rs`, `topology.rs`) take a window and
return a bounded page. `GET /topology` without `?live=` is the static graph
unchanged; the parameter only appends edges, so a renderer that knows the static
kinds keeps working.

`models::hardware_json` is the one shape for a machine: the catalog envelope,
`GET /models/hardware`, and `POST /nodes/{id}/probe` all use it, so it always
names the node, its status, and whether containers there can have a GPU next to
the measurement. A second shape would let those three drift apart.

## Work packages

A route may be registered and documented before its handler exists: the stub
answers `501 server.not_implemented`. This is how parallel packages share one
contract. A package fills the handler bodies in its file and touches nothing
in `mod.rs` or `openapi.rs`.

## Extending

Add the handler to the file of its resource, then add the route in `mod.rs`
**and** the operation in `openapi.rs`. The OpenAPI test fails if a route is
documented without existing, or the reverse.

## The terminal route

`GET /sandboxes/{id}/terminal` is the only WebSocket in this layer, and it is
still a handler and not a rule:

1. the `Origin` header is checked against `config.origins` and against the
   request's own host, because a WebSocket is not covered by the same-origin
   policy and a session cookie is. A request without an `Origin` is accepted only
   for a bearer token;
2. `terminal_service::open` runs **before** the upgrade, so a missing permission,
   a stopped sandbox, or a full quota is a 403, a 409, or a 429 with a message;
3. after `on_upgrade`, `BrowserSocket` adapts axum's messages to the service's
   `ClientFrame`/`ServerFrame` port, and `attach` runs the session.

The close frame the console shows comes from the service; the handler only adds
the WebSocket close. A refusal that happens before the upgrade is a normal HTTP
error with the published envelope, which is why the terminal route is the one
place in this layer where a quota is a status code rather than a frame.

`sandboxes_vnc.rs` is the desktop route. It follows the terminal's rules: the
origin is checked first, the permission and the sandbox state before the
upgrade, and then frames are moved between the browser and the runner without
being read. Driving needs `SandboxExec`; `?view=1` needs only `SandboxRead`, and
a caller without `SandboxExec` is view-only even without it — the runner then
drops all input. Each connection is a `desktop` presence row, opened after the
upgrade and closed when the stream ends; a failure there is logged and never
ends the stream. `GET /sandboxes/{id}/live/{kind}` (in `metrics.rs`) is the read-only
live view (`connections`); the kind is a closed list. `POST
/sandboxes/{id}/allow` creates an enabled allow rule for one destination in one
step (idempotent) — the one-click release from the Traffic tab.

## Multi-tenant and multi-node routes

`tenancy.rs` (organisations, sites, grants, invitations), `oidc.rs` (sign-in providers, callback),
`node_join.rs` (join tokens and the public join routes, node package, moves), `images.rs` (registry,
assignments, matrix), `hosting.rs` (provider accounts, rented machines, cloud-init). The join routes and
the invitation preview are public on purpose: the token in the path is the credential.

## Workbox control routes

`agent_auth.rs`, `agent_routing.rs`, `control.rs`, `presence.rs`, `rule_bulk.rs`, `model_grants.rs`,
`model_readiness.rs`, `node_connect.rs` and `move_preflight.rs` carry the workbox's endpoints. Each
handler parses, authorises through `Auth`, and delegates; the two internal routes
(`accounting/models/{sandbox}`, `node/egress-lock`) authenticate a service instead — `node/egress-lock`
verifies the node token in the service, with the same check that guards the node package fetch.

## Content privacy routes

`privacy.rs` (settings, one inspect, incidents, purge), `privacy_report.rs` (export and summary),
`privacy_allowlist.rs`, `privacy_reveal.rs` and `privacy_rescan.rs` carry DLP. The allowlist's
handlers parse a body that names a detector and a fingerprint, never a value: an exemption is
recognised by the hash the next inspection computes again. Which scope is enough (`PolicyWrite`
for the environment, `SandboxPolicy` for one sandbox), who may allow a credential, and the audit
and live-event write all live in the service.
