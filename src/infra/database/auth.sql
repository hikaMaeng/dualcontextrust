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
