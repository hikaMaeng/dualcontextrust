CREATE TABLE IF NOT EXISTS dc_graph_revisions (
    revision text PRIMARY KEY CHECK (revision ~ '^[0-9a-f]{64}$'),
    definition jsonb NOT NULL,
    plan jsonb NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp()
);

CREATE TABLE IF NOT EXISTS dc_graph_pointer (
    id integer PRIMARY KEY CHECK (id = 1),
    generation bigint NOT NULL DEFAULT 0 CHECK (generation >= 0),
    active_revision text REFERENCES dc_graph_revisions(revision)
);

INSERT INTO dc_graph_pointer (id) VALUES (1) ON CONFLICT DO NOTHING;
