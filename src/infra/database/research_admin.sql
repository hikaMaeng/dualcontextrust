CREATE TABLE IF NOT EXISTS dc_research_admin_ids (
    collection text PRIMARY KEY,
    last_id integer NOT NULL CHECK (last_id >= 0)
);

CREATE TABLE IF NOT EXISTS dc_routing_authoring (
    collection text NOT NULL CHECK (collection IN ('queries','findings','checks','crawl')),
    id integer NOT NULL CHECK (id > 0),
    body jsonb NOT NULL CHECK (jsonb_typeof(body) = 'object'),
    PRIMARY KEY (collection, id)
);

UPDATE dc_routing_authoring
SET body = body || jsonb_build_object('status', 'cancelled', 'finishedAt', now())
WHERE collection='checks' AND body->>'status' IN ('queued','running');

UPDATE dc_routing_authoring
SET body = body || jsonb_build_object('status', 'error', 'running', false, 'finishedAt', now(),
    'error', 'Crawl was interrupted by service restart')
WHERE collection='crawl' AND body->>'status'='running';

DO $migration$
BEGIN
    IF to_regclass('public.routing_queries') IS NULL OR
       EXISTS (SELECT 1 FROM dc_research_admin_ids WHERE collection = 'legacy-authoring-imported') THEN
        RETURN;
    END IF;

    INSERT INTO dc_routing_authoring (collection, id, body)
    SELECT 'queries', q.id, jsonb_build_object('id', q.id,'researcherId', q.researcher_id,
        'text', q.text, 'kind', q.kind,'purpose', q.purpose,'expect', q.expect,
        'expectedOthers', q.expected_others,'source', q.source,'createdAt', q.created_at)
    FROM routing_queries q
    ON CONFLICT DO NOTHING;

    INSERT INTO dc_routing_authoring (collection, id, body)
    SELECT 'findings', f.id, jsonb_build_object('id', f.id,
        'target', jsonb_build_object('kind', f.target_kind, 'id', f.target_id),
        'observation', f.observation,'evidence', f.evidence,'settings', f.settings,
        'author', f.author,'status', f.status,'createdAt', f.created_at,'updatedAt', f.updated_at)
    FROM routing_findings f
    ON CONFLICT DO NOTHING;

    INSERT INTO dc_routing_authoring (collection, id, body)
    SELECT 'checks', c.id, jsonb_build_object('id', c.id, 'researcherId', c.researcher_id,
        'status', case when c.status in ('queued','running') then 'cancelled' else c.status end,
        'progress', jsonb_build_object('done', c.progress_done,'total', c.progress_total),
        'snapshot', c.snapshot,'result', c.result,'error', c.error,'createdAt', c.created_at,'finishedAt', c.finished_at)
    FROM routing_checks c
    ON CONFLICT DO NOTHING;

    INSERT INTO dc_research_admin_ids (collection,last_id)
    VALUES ('legacy-authoring-imported',0)
    ON CONFLICT DO NOTHING;
END
$migration$;
