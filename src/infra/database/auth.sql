CREATE TABLE IF NOT EXISTS dc_auth_users (
    email text PRIMARY KEY,
    password_hash text NOT NULL
);

CREATE TABLE IF NOT EXISTS dc_auth_sessions (
    id_hash bytea PRIMARY KEY,
    data jsonb NOT NULL,
    expires_at bigint NOT NULL
);

CREATE INDEX IF NOT EXISTS dc_auth_sessions_expiry ON dc_auth_sessions (expires_at);

-- A null owner records a removed account. Never give its projects to the next login.
CREATE TABLE IF NOT EXISTS dc_project_owners (
    project text PRIMARY KEY REFERENCES dc_project_registry(id),
    email text REFERENCES dc_auth_users(email) ON DELETE SET NULL
);
CREATE INDEX IF NOT EXISTS dc_project_owners_email ON dc_project_owners(email);

CREATE TABLE IF NOT EXISTS dc_project_members (
    project text NOT NULL REFERENCES dc_project_registry(id),
    email text NOT NULL REFERENCES dc_auth_users(email) ON DELETE CASCADE,
    PRIMARY KEY (project, email)
);
CREATE INDEX IF NOT EXISTS dc_project_members_email ON dc_project_members(email);

CREATE OR REPLACE VIEW dc_project_access AS
    SELECT project, email, true AS is_owner FROM dc_project_owners WHERE email IS NOT NULL
    UNION ALL
    SELECT project, email, false FROM dc_project_members;

ALTER TABLE dc_project_registry ADD COLUMN IF NOT EXISTS integration_only boolean NOT NULL DEFAULT false;
ALTER TABLE dc_project_registry ADD COLUMN IF NOT EXISTS integration_generation uuid NOT NULL DEFAULT gen_random_uuid();
ALTER TABLE dc_auth_users ADD COLUMN IF NOT EXISTS account_generation uuid NOT NULL DEFAULT gen_random_uuid();

CREATE TABLE IF NOT EXISTS dc_integration_tokens (
    id text PRIMARY KEY,
    digest bytea NOT NULL,
    name text NOT NULL,
    project text NOT NULL REFERENCES dc_project_registry(id) ON DELETE CASCADE,
    generation uuid NOT NULL,
    issuer text NOT NULL REFERENCES dc_auth_users(email) ON DELETE CASCADE,
    issuer_generation uuid NOT NULL,
    kind text NOT NULL CHECK (kind IN ('query','manage')),
    expires_at timestamptz NOT NULL,
    revoked_at timestamptz,
    used_at timestamptz
);
CREATE INDEX IF NOT EXISTS dc_integration_tokens_by_project ON dc_integration_tokens(project, generation);
CREATE TABLE IF NOT EXISTS dc_integration_audit (
    request_id text PRIMARY KEY,
    token_id text NOT NULL,
    project text NOT NULL,
    operation text NOT NULL,
    outcome int NOT NULL,
    studio_run text,
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE OR REPLACE FUNCTION dc_ui_catalog_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM pg_notify('dc_ui', 'catalog');
    RETURN NULL;
END $$;
CREATE OR REPLACE TRIGGER dc_ui_registry AFTER INSERT OR UPDATE OR DELETE ON dc_project_registry
    FOR EACH ROW EXECUTE FUNCTION dc_ui_catalog_changed();
CREATE OR REPLACE TRIGGER dc_ui_templates AFTER INSERT OR UPDATE OR DELETE ON dc_template_jobs
    FOR EACH ROW EXECUTE FUNCTION dc_ui_catalog_changed();
CREATE OR REPLACE TRIGGER dc_ui_members AFTER INSERT OR UPDATE OR DELETE ON dc_project_members
    FOR EACH ROW EXECUTE FUNCTION dc_ui_catalog_changed();
CREATE OR REPLACE TRIGGER dc_ui_owners AFTER INSERT OR UPDATE OR DELETE ON dc_project_owners
    FOR EACH ROW EXECUTE FUNCTION dc_ui_catalog_changed();
