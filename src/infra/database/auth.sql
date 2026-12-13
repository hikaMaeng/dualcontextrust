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
