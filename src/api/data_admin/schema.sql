CREATE TABLE IF NOT EXISTS datasets (
    id serial PRIMARY KEY,
    name text NOT NULL UNIQUE,
    description text NOT NULL DEFAULT '',
    source jsonb NOT NULL,
    mapping jsonb,
    chunking jsonb NOT NULL,
    embedding jsonb NOT NULL,
    limits jsonb NOT NULL DEFAULT '{}',
    license text,
    active_build_id integer,
    previous_build_id integer,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS dataset_builds (
    id serial PRIMARY KEY,
    dataset_id integer NOT NULL REFERENCES datasets(id) ON DELETE CASCADE,
    status text NOT NULL DEFAULT 'queued',
    documents_read integer NOT NULL DEFAULT 0,
    chunks_made integer NOT NULL DEFAULT 0,
    vectors_stored integer NOT NULL DEFAULT 0,
    vectors_copied integer NOT NULL DEFAULT 0,
    documents_skipped integer NOT NULL DEFAULT 0,
    expected_documents integer,
    error text,
    error_code text,
    usage jsonb,
    snapshot jsonb NOT NULL,
    revision jsonb,
    cursor jsonb,
    table_name text,
    cancel_requested boolean NOT NULL DEFAULT false,
    created_at timestamptz NOT NULL DEFAULT now(),
    started_at timestamptz,
    finished_at timestamptz
);

ALTER TABLE dataset_builds ADD COLUMN IF NOT EXISTS dc_native boolean NOT NULL DEFAULT false;
ALTER TABLE dataset_builds ADD COLUMN IF NOT EXISTS dc_resync boolean NOT NULL DEFAULT false;
ALTER TABLE dataset_builds ADD COLUMN IF NOT EXISTS dc_attempts integer NOT NULL DEFAULT 0;
CREATE INDEX IF NOT EXISTS dataset_builds_dataset ON dataset_builds (dataset_id, id DESC);
CREATE INDEX IF NOT EXISTS dc_dataset_builds_open ON dataset_builds (id)
    WHERE dc_native AND status NOT IN ('ready','failed','cancelled');

-- Import scripts also enqueue builds directly in the project database.
CREATE OR REPLACE FUNCTION dc_notify_build() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM pg_notify('dc_wakeup', 'dataset');
    RETURN NULL;
END $$;
CREATE OR REPLACE TRIGGER dc_build_inserted AFTER INSERT ON dataset_builds
    FOR EACH ROW WHEN (NEW.dc_native AND NEW.status='queued') EXECUTE FUNCTION dc_notify_build();

CREATE TABLE IF NOT EXISTS dc_dataset_bm25_corpus (
    build_id integer PRIMARY KEY REFERENCES dataset_builds(id) ON DELETE CASCADE,
    n bigint NOT NULL DEFAULT 0,
    avgdl double precision NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS dc_dataset_bm25_chunks (
    build_id integer NOT NULL REFERENCES dc_dataset_bm25_corpus(build_id) ON DELETE CASCADE,
    id bigint NOT NULL,
    lexemes tsvector NOT NULL,
    length bigint NOT NULL,
    PRIMARY KEY (build_id, id)
);

CREATE INDEX IF NOT EXISTS dc_dataset_bm25_lexemes ON dc_dataset_bm25_chunks USING gin (lexemes);
-- Drop only cached lexical data built before Unicode normalization.
ALTER TABLE dc_dataset_bm25_corpus ADD COLUMN IF NOT EXISTS analyzer_version integer;
DELETE FROM dc_dataset_bm25_corpus WHERE analyzer_version IS NULL;
ALTER TABLE dc_dataset_bm25_corpus ALTER COLUMN analyzer_version SET DEFAULT 2;

DO $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'datasets_active_build_fk' AND conrelid = 'public.datasets'::regclass) THEN
        ALTER TABLE public.datasets ADD CONSTRAINT datasets_active_build_fk FOREIGN KEY (active_build_id) REFERENCES public.dataset_builds(id) ON DELETE SET NULL;
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'datasets_previous_build_fk' AND conrelid = 'public.datasets'::regclass) THEN
        ALTER TABLE public.datasets ADD CONSTRAINT datasets_previous_build_fk FOREIGN KEY (previous_build_id) REFERENCES public.dataset_builds(id) ON DELETE SET NULL;
    END IF;
END
$$;

CREATE TABLE IF NOT EXISTS hf_settings (
    id integer PRIMARY KEY CHECK (id = 1),
    token text NOT NULL DEFAULT '',
    updated_at timestamptz
);
INSERT INTO hf_settings (id) VALUES (1) ON CONFLICT (id) DO NOTHING;

CREATE TABLE IF NOT EXISTS dc_dataset_uploads (
    upload_id text NOT NULL,
    filename text NOT NULL,
    original_name text NOT NULL,
    format text NOT NULL,
    sha256 text NOT NULL,
    bytes bytea NOT NULL,
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (upload_id, filename)
);

CREATE OR REPLACE FUNCTION dc_prepare_dataset_table(dataset integer, build integer, dimensions integer, mrl integer)
RETURNS text LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public AS $$
DECLARE table_key text := format('ds_u%s_b%s', dataset, build);
BEGIN
    IF dataset <= 0 OR build <= 0 OR dimensions NOT BETWEEN 1 AND 16000 OR
       (mrl IS NULL AND dimensions > 2000) OR
       (mrl IS NOT NULL AND (mrl NOT BETWEEN 1 AND 2000 OR mrl > dimensions)) THEN
        RAISE EXCEPTION 'invalid dataset build table';
    END IF;
    PERFORM 1 FROM public.datasets WHERE id = dataset FOR SHARE;
    IF NOT FOUND THEN
        RETURN NULL;
    END IF;
    PERFORM 1 FROM public.dataset_builds
        WHERE id = build AND dataset_id = dataset AND dc_native AND status = 'embedding' AND NOT cancel_requested
        FOR UPDATE;
    IF NOT FOUND THEN
        RETURN NULL;
    END IF;
    EXECUTE format('CREATE TABLE IF NOT EXISTS public.%I (
        id bigserial PRIMARY KEY, doc_id text NOT NULL, source_id text, chunk_index integer NOT NULL,
        title text NOT NULL, body text NOT NULL, token_count integer NOT NULL, content_hash text NOT NULL,
        embedding public.vector(%s) NOT NULL,
        embedding_mrl %s, UNIQUE(doc_id,chunk_index))',
        table_key, dimensions, CASE WHEN mrl IS NULL THEN 'public.vector' ELSE format('public.vector(%s)', mrl) END);
    EXECUTE format('CREATE INDEX IF NOT EXISTS %I ON public.%I USING hnsw (%I public.vector_cosine_ops)',
        table_key || '_cosine', table_key, CASE WHEN mrl IS NULL THEN 'embedding' ELSE 'embedding_mrl' END);
    EXECUTE format('GRANT SELECT, INSERT, UPDATE, DELETE ON public.%I TO %I', table_key, session_user);
    EXECUTE format('GRANT USAGE ON SEQUENCE public.%I TO %I', table_key || '_id_seq', session_user);
    INSERT INTO public.dc_legacy_sources (table_name) VALUES (table_key) ON CONFLICT DO NOTHING;
    UPDATE public.dataset_builds SET table_name = table_key WHERE id = build AND dataset_id = dataset;
    RETURN table_key;
END $$;

CREATE OR REPLACE FUNCTION dc_dataset_run_in_use(dataset integer, build integer)
RETURNS boolean LANGUAGE sql STABLE SET search_path = pg_catalog, public AS $$
    SELECT EXISTS (
        SELECT 1 FROM public.dc_runs r
        CROSS JOIN LATERAL jsonb_array_elements(r.pinned_job#>'{settings,config,researchers}') source
        WHERE r.pinned_job IS NOT NULL AND r.failure IS NULL
          AND r.snapshot->>'termination' IS NULL AND (r.deadline_at IS NULL OR r.deadline_at>now())
          AND source->>'type' IN ('pgvector','hybrid') AND source->'config'->'datasetId'=to_jsonb(dataset)
          AND (build IS NULL OR NOT (source->'config' ? 'citedDatasetBuild')
               OR source->'config'->'citedDatasetBuild'=to_jsonb(build))
    )
$$;

CREATE OR REPLACE FUNCTION dc_remove_dataset_table(dataset integer, build integer)
RETURNS boolean LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public AS $$
DECLARE table_key text := format('ds_u%s_b%s', dataset, build);
BEGIN
    IF dataset <= 0 OR build <= 0 THEN
        RETURN false;
    END IF;
    PERFORM 1 FROM public.dataset_builds WHERE id = build AND dataset_id = dataset AND table_name = table_key FOR UPDATE;
    IF NOT FOUND OR EXISTS (
        SELECT 1 FROM public.datasets WHERE id = dataset AND (active_build_id = build OR previous_build_id = build)
    ) OR dc_dataset_run_in_use(dataset, build) THEN
        RETURN false;
    END IF;
    EXECUTE format('DROP TABLE IF EXISTS public.%I', table_key);
    DELETE FROM public.dc_dataset_bm25_corpus WHERE build_id = build;
    DELETE FROM public.dc_legacy_sources WHERE table_name = table_key;
    UPDATE public.dataset_builds SET table_name = NULL WHERE id = build AND dataset_id = dataset;
    RETURN true;
END $$;

REVOKE ALL ON FUNCTION dc_prepare_dataset_table(integer,integer,integer,integer) FROM PUBLIC;
REVOKE ALL ON FUNCTION dc_remove_dataset_table(integer,integer) FROM PUBLIC;
REVOKE ALL ON FUNCTION dc_dataset_run_in_use(integer,integer) FROM PUBLIC;
