-- Review fixes (ADR 0059-0064): agent routing, the DLP data model, DNS precedence,
-- node roles, MFA, role bindings and MCP tool allowlists.

-- Agent routing ----------------------------------------------------------------------------
CREATE TABLE sandbox_agent_routing (
    sandbox_id     uuid PRIMARY KEY REFERENCES sandboxes(id) ON DELETE CASCADE,
    environment_id uuid NOT NULL REFERENCES environments(id) ON DELETE CASCADE,
    subscription_via_accounting boolean NOT NULL DEFAULT true,
    updated_at     timestamptz NOT NULL DEFAULT now()
);
ALTER TABLE sandbox_agent_routing ENABLE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS tenant_isolation ON sandbox_agent_routing;
CREATE POLICY tenant_isolation ON sandbox_agent_routing
    USING (environment_id = current_setting('app.environment_id', true)::uuid)
    WITH CHECK (environment_id = current_setting('app.environment_id', true)::uuid);
COMMENT ON TABLE sandbox_agent_routing IS
    'Does the sandbox send subscription model traffic through the accounting proxy (passthrough)?';

-- DLP: settings ---------------------------------------------------------------------------
ALTER TABLE privacy_settings
    ADD COLUMN IF NOT EXISTS allow_reveal boolean NOT NULL DEFAULT false,
    ADD COLUMN IF NOT EXISTS keep_chats boolean NOT NULL DEFAULT false,
    ADD COLUMN IF NOT EXISTS chat_retention_days integer NOT NULL DEFAULT 30
        CHECK (chat_retention_days BETWEEN 1 AND 3650),
    ADD COLUMN IF NOT EXISTS fail_closed boolean NOT NULL DEFAULT false,
    ADD COLUMN IF NOT EXISTS max_inspect_bytes integer NOT NULL DEFAULT 1048576
        CHECK (max_inspect_bytes BETWEEN 65536 AND 16777216);

ALTER TABLE privacy_settings DROP CONSTRAINT IF EXISTS privacy_settings_detectors_known;
ALTER TABLE privacy_settings ADD CONSTRAINT privacy_settings_detectors_known CHECK (
    detectors <@ ARRAY['credentials', 'api_keys', 'email_addresses',
                       'person_names', 'ip_addresses', 'hostnames',
                       'phone_numbers', 'iban', 'credit_cards',
                       'financial_data', 'national_ids']::text[]);

CREATE TABLE privacy_org_settings (
    organization_id    uuid PRIMARY KEY REFERENCES organizations(id) ON DELETE CASCADE,
    mode               text NOT NULL DEFAULT 'strict' CHECK (mode IN ('off','observe','review','strict')),
    detectors          text[] NOT NULL DEFAULT '{}',
    actions            jsonb NOT NULL DEFAULT '{}'::jsonb,
    block_cloud_egress boolean NOT NULL DEFAULT false,
    retention_days     integer NOT NULL DEFAULT 30 CHECK (retention_days BETWEEN 1 AND 3650),
    allow_reveal       boolean NOT NULL DEFAULT false,
    keep_chats         boolean NOT NULL DEFAULT false,
    chat_retention_days integer NOT NULL DEFAULT 30 CHECK (chat_retention_days BETWEEN 1 AND 3650),
    fail_closed        boolean NOT NULL DEFAULT false,
    updated_by         uuid REFERENCES users(id) ON DELETE SET NULL,
    updated_at         timestamptz NOT NULL DEFAULT now()
);

-- DLP: richer incidents -------------------------------------------------------------------
ALTER TABLE privacy_incidents
    ADD COLUMN IF NOT EXISTS request_id text,
    ADD COLUMN IF NOT EXISTS conversation text,
    ADD COLUMN IF NOT EXISTS node_id uuid,
    ADD COLUMN IF NOT EXISTS direction text
        CHECK (direction IS NULL OR direction IN ('outbound','inbound')),
    ADD COLUMN IF NOT EXISTS configured_action text,
    ADD COLUMN IF NOT EXISTS replacement text
        CHECK (replacement IS NULL OR length(replacement) <= 300),
    ADD COLUMN IF NOT EXISTS source text NOT NULL DEFAULT 'filter'
        CHECK (source IN ('filter','document','ai_rescan')),
    ADD COLUMN IF NOT EXISTS reveal_until timestamptz;

CREATE INDEX IF NOT EXISTS privacy_incidents_env_time_idx
    ON privacy_incidents (environment_id, created_at DESC);

-- DLP: allowlist --------------------------------------------------------------------------
CREATE TABLE privacy_allowlist (
    id                uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    environment_id    uuid NOT NULL REFERENCES environments(id) ON DELETE CASCADE,
    sandbox_id        uuid REFERENCES sandboxes(id) ON DELETE CASCADE,
    detector          text NOT NULL,
    value_fingerprint text NOT NULL CHECK (value_fingerprint ~ '^[0-9a-f]{64}$'),
    destination       text,
    reason            text NOT NULL CHECK (length(reason) BETWEEN 3 AND 500),
    expires_at        timestamptz,
    created_by        uuid REFERENCES users(id) ON DELETE SET NULL,
    created_at        timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX privacy_allowlist_lookup_idx
    ON privacy_allowlist (environment_id, detector, value_fingerprint);

-- DLP: the encrypted holding for "show once" ----------------------------------------------
CREATE TABLE privacy_reveals (
    incident_id    uuid PRIMARY KEY REFERENCES privacy_incidents(id) ON DELETE CASCADE,
    environment_id uuid NOT NULL REFERENCES environments(id) ON DELETE CASCADE,
    ciphertext     bytea NOT NULL,
    nonce          bytea NOT NULL,
    expires_at     timestamptz NOT NULL
);

-- DLP: chat records -----------------------------------------------------------------------
CREATE TABLE chat_records (
    id             uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    environment_id uuid NOT NULL REFERENCES environments(id) ON DELETE CASCADE,
    sandbox_id     uuid NOT NULL REFERENCES sandboxes(id) ON DELETE CASCADE,
    created_at     timestamptz NOT NULL DEFAULT now(),
    request_id     text,
    conversation   text,
    provider       text,
    model          text,
    path           text,
    action         text NOT NULL CHECK (action IN ('forwarded','replaced','blocked','observed')),
    original_enc   bytea,
    original_nonce bytea,
    transformed    text,
    response_text  text,
    findings       jsonb NOT NULL DEFAULT '[]'::jsonb,
    bytes_in       bigint NOT NULL DEFAULT 0,
    bytes_out      bigint NOT NULL DEFAULT 0
);
CREATE INDEX chat_records_sandbox_idx
    ON chat_records (environment_id, sandbox_id, created_at DESC);

-- DLP: re-scan jobs -----------------------------------------------------------------------
CREATE TABLE privacy_rescans (
    id             uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    environment_id uuid NOT NULL REFERENCES environments(id) ON DELETE CASCADE,
    sandbox_id     uuid REFERENCES sandboxes(id) ON DELETE CASCADE,
    from_ts        timestamptz NOT NULL,
    to_ts          timestamptz NOT NULL,
    model          text NOT NULL,
    state          text NOT NULL DEFAULT 'queued'
        CHECK (state IN ('queued','running','done','failed')),
    findings       integer NOT NULL DEFAULT 0,
    suggestions    jsonb NOT NULL DEFAULT '[]'::jsonb,
    error          text,
    created_by     uuid REFERENCES users(id) ON DELETE SET NULL,
    created_at     timestamptz NOT NULL DEFAULT now(),
    finished_at    timestamptz
);


ALTER TABLE privacy_allowlist ENABLE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON privacy_allowlist
    USING (environment_id = current_setting('app.environment_id', true)::uuid)
    WITH CHECK (environment_id = current_setting('app.environment_id', true)::uuid);

ALTER TABLE privacy_reveals ENABLE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON privacy_reveals
    USING (environment_id = current_setting('app.environment_id', true)::uuid)
    WITH CHECK (environment_id = current_setting('app.environment_id', true)::uuid);

ALTER TABLE chat_records ENABLE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON chat_records
    USING (environment_id = current_setting('app.environment_id', true)::uuid)
    WITH CHECK (environment_id = current_setting('app.environment_id', true)::uuid);

ALTER TABLE privacy_rescans ENABLE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON privacy_rescans
    USING (environment_id = current_setting('app.environment_id', true)::uuid)
    WITH CHECK (environment_id = current_setting('app.environment_id', true)::uuid);


-- (the placeholder above was never valid; see the blocks below.)
-- (privacy_allowlist, privacy_reveals, chat_records, privacy_rescans, privacy_org rows are
--  organisation-scoped and read through an explicit join, so only the four need RLS here. Note
--  the placeholder line above is removed before this migration runs.)

-- Precedence -------------------------------------------------------------------------------
ALTER TABLE dns_rules ADD COLUMN IF NOT EXISTS hard boolean NOT NULL DEFAULT false;
ALTER TABLE network_rules ADD COLUMN IF NOT EXISTS hard boolean NOT NULL DEFAULT false;
COMMENT ON COLUMN dns_rules.hard IS 'A hard deny cannot be overridden by a sandbox-scoped allow (ADR 0062).';

-- Node roles ------------------------------------------------------------------------------
ALTER TABLE nodes ADD COLUMN IF NOT EXISTS role text NOT NULL DEFAULT 'both';
ALTER TABLE nodes ADD CONSTRAINT nodes_role_valid
    CHECK (role IN ('sandboxes','models','both'));

-- MFA --------------------------------------------------------------------------------------
CREATE TABLE user_mfa (
    user_id      uuid PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    secret_ref   text NOT NULL,
    enabled      boolean NOT NULL DEFAULT false,
    created_at   timestamptz NOT NULL DEFAULT now(),
    last_used_at timestamptz
);
COMMENT ON TABLE user_mfa IS 'TOTP second factor; the secret lives in the vault, locator only.';

-- Role bindings ------------------------------------------------------------------------------
CREATE TABLE role_bindings (
    id              uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    organization_id uuid NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    user_id         uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    role            text NOT NULL CHECK (role IN ('viewer','member','operator','admin')),
    scope_type      text NOT NULL CHECK (scope_type IN ('organization','datacenter','site','environment','sandbox')),
    scope_id        uuid,
    created_by      uuid REFERENCES users(id) ON DELETE SET NULL,
    created_at      timestamptz NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX role_bindings_unique ON role_bindings
    (user_id, role, scope_type, coalesce(scope_id, '00000000-0000-0000-0000-000000000000'::uuid));

-- MCP tool allowlist ------------------------------------------------------------------------
CREATE TABLE mcp_tool_allowlist (
    id             uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    environment_id uuid NOT NULL REFERENCES environments(id) ON DELETE CASCADE,
    scope_type     text NOT NULL CHECK (scope_type IN ('environment','user','sandbox')),
    scope_id       uuid,
    server_key     text NOT NULL,
    tools          text[] NOT NULL DEFAULT '{}',
    created_at     timestamptz NOT NULL DEFAULT now()
);
ALTER TABLE mcp_tool_allowlist ENABLE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON mcp_tool_allowlist
    USING (environment_id = current_setting('app.environment_id', true)::uuid)
    WITH CHECK (environment_id = current_setting('app.environment_id', true)::uuid);

