CREATE TABLE IF NOT EXISTS dc_documents (
    id text NOT NULL,
    revision text NOT NULL,
    sequence bigint GENERATED ALWAYS AS IDENTITY,
    body jsonb NOT NULL,
    PRIMARY KEY (id, revision)
);
CREATE INDEX IF NOT EXISTS dc_documents_current ON dc_documents (id, sequence DESC);

-- A candidate project is published once. A new preview replaces the draft, never a release.
CREATE TABLE IF NOT EXISTS dc_integration_bundle (
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    id text NOT NULL,
    token_id text NOT NULL,
    generation text NOT NULL,
    digest text NOT NULL,
    baseline jsonb NOT NULL,
    payload jsonb NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    request_id text,
    published_revision text,
    published_at timestamptz,
    CHECK ((published_at IS NULL) = (published_revision IS NULL)),
    CHECK ((published_at IS NULL) = (request_id IS NULL))
);

CREATE TABLE IF NOT EXISTS dc_runs (
    id text PRIMARY KEY,
    snapshot jsonb NOT NULL,
    failure text,
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS dc_run_artifacts (
    run_id text NOT NULL REFERENCES dc_runs(id) ON DELETE CASCADE,
    key text NOT NULL,
    value jsonb NOT NULL,
    PRIMARY KEY (run_id, key)
);

CREATE TABLE IF NOT EXISTS dc_entry_outbox (
    run_id text NOT NULL REFERENCES dc_runs(id),
    event_id text NOT NULL,
    event jsonb NOT NULL,
    published_at timestamptz,
    PRIMARY KEY (run_id, event_id)
);
ALTER TABLE dc_entry_outbox ADD COLUMN IF NOT EXISTS event_id text;
UPDATE dc_entry_outbox SET event_id=event->>'id' WHERE event_id IS NULL;
ALTER TABLE dc_entry_outbox ALTER COLUMN event_id SET NOT NULL;
DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM pg_constraint WHERE conrelid='dc_entry_outbox'::regclass
               AND contype='p' AND cardinality(conkey)=1) THEN
        ALTER TABLE dc_entry_outbox DROP CONSTRAINT dc_entry_outbox_pkey,
            ADD PRIMARY KEY (run_id, event_id);
    END IF;
END $$;
CREATE INDEX IF NOT EXISTS dc_pending_entry ON dc_entry_outbox (run_id) WHERE published_at IS NULL;
ALTER TABLE dc_runs ADD COLUMN IF NOT EXISTS request jsonb;
ALTER TABLE dc_runs ADD COLUMN IF NOT EXISTS settings_revision bigint;
ALTER TABLE dc_runs ADD COLUMN IF NOT EXISTS pinned_job jsonb;
ALTER TABLE dc_runs ADD COLUMN IF NOT EXISTS deadline_at timestamptz;
ALTER TABLE dc_runs ADD COLUMN IF NOT EXISTS recovery_after timestamptz;
ALTER TABLE dc_runs ADD COLUMN IF NOT EXISTS model_calls bigint NOT NULL DEFAULT 0;
ALTER TABLE dc_runs ADD COLUMN IF NOT EXISTS model_reserved_tokens bigint NOT NULL DEFAULT 0;
-- Recompute on snapshot writes, including legacy rows during migration.
ALTER TABLE dc_runs ADD COLUMN IF NOT EXISTS run_phase text GENERATED ALWAYS AS (
    CASE
        WHEN snapshot->>'termination' IS NULL THEN 'running'
        WHEN NOT jsonb_path_exists(snapshot, '$.pending_finalizers ? (@ > 0)') THEN 'finished'
        WHEN snapshot#>>'{termination,drain}'='true' THEN 'draining'
        ELSE 'stopped'
    END
) STORED;
CREATE INDEX IF NOT EXISTS dc_running_deadline ON dc_runs (deadline_at,id)
    WHERE failure IS NULL AND run_phase='running';
CREATE INDEX IF NOT EXISTS dc_recoverable_runs ON dc_runs (recovery_after NULLS FIRST,id)
    WHERE failure IS NULL AND run_phase IN ('running','draining');
DROP INDEX IF EXISTS dc_run_deadline, dc_run_recovery;

CREATE OR REPLACE FUNCTION dc_notify_entry() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM pg_notify('dc_wakeup', '');
    RETURN NULL;
END $$;
CREATE OR REPLACE TRIGGER dc_entry_inserted AFTER INSERT ON dc_entry_outbox
    FOR EACH ROW WHEN (NEW.published_at IS NULL) EXECUTE FUNCTION dc_notify_entry();
CREATE TABLE IF NOT EXISTS dc_run_claims (
    run_id text NOT NULL REFERENCES dc_runs(id),
    event_id text NOT NULL,
    attempt bigint NOT NULL,
    leased_until timestamptz NOT NULL,
    PRIMARY KEY (run_id, event_id)
);
CREATE TABLE IF NOT EXISTS dc_run_invocations (
    key text PRIMARY KEY,
    fingerprint text,
    run_id text UNIQUE REFERENCES dc_runs(id),
    cancelled boolean NOT NULL DEFAULT false
);
CREATE INDEX IF NOT EXISTS dc_run_history ON dc_runs (created_at DESC) WHERE request IS NOT NULL;

CREATE TABLE IF NOT EXISTS dc_workspace (
    id int PRIMARY KEY CHECK (id = 1),
    revision bigint NOT NULL DEFAULT 1,
    config jsonb NOT NULL,
    embedding_key text NOT NULL DEFAULT '',
    chat_key text NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS dc_legacy_sources (
    table_name text PRIMARY KEY
);

-- On Windows the default PostgreSQL parser can lose byte alignment after
-- supplementary code points. Only sanitize the lexical copy, never the source.
CREATE OR REPLACE FUNCTION public.dc_search_text(value text)
RETURNS text LANGUAGE SQL IMMUTABLE STRICT PARALLEL SAFE
RETURN regexp_replace(normalize(value, NFC) COLLATE "C", U&'[\+010000-\+10ffff]', ' ', 'g');

CREATE TABLE IF NOT EXISTS dc_imported_documents (
    id text PRIMARY KEY,
    revision text NOT NULL,
    title text NOT NULL,
    body text NOT NULL,
    origin text,
    search tsvector GENERATED ALWAYS AS (
        setweight(to_tsvector('simple', public.dc_search_text(title)), 'A') ||
        setweight(to_tsvector('simple', public.dc_search_text(body)), 'D')
    ) STORED
);
CREATE INDEX IF NOT EXISTS dc_imported_documents_search ON dc_imported_documents USING gin(search);
ALTER TABLE dc_imported_documents ADD COLUMN IF NOT EXISTS search_ko tsvector GENERATED ALWAYS AS (
    setweight(to_tsvector('public.korean'::regconfig, public.dc_search_text(title)), 'A') ||
    setweight(to_tsvector('public.korean'::regconfig, public.dc_search_text(body)), 'D')
) STORED;
CREATE INDEX IF NOT EXISTS dc_imported_documents_search_ko ON dc_imported_documents USING gin(search_ko);
DO $upgrade$
BEGIN
    IF EXISTS (
        SELECT FROM information_schema.columns
        WHERE table_schema='public' AND table_name='dc_imported_documents'
          AND column_name IN ('search','search_ko')
          AND generation_expression NOT LIKE '%dc_search_text(%'
    ) THEN
        ALTER TABLE public.dc_imported_documents
            ALTER COLUMN search SET EXPRESSION AS (
                setweight(to_tsvector('simple', public.dc_search_text(title)), 'A') ||
                setweight(to_tsvector('simple', public.dc_search_text(body)), 'D')),
            ALTER COLUMN search_ko SET EXPRESSION AS (
                setweight(to_tsvector('public.korean'::regconfig, public.dc_search_text(title)), 'A') ||
                setweight(to_tsvector('public.korean'::regconfig, public.dc_search_text(body)), 'D'));
    END IF;
END
$upgrade$;
