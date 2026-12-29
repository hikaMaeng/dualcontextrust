UPDATE dc_routing_authoring
SET body = body || jsonb_build_object('status', 'cancelled', 'finishedAt', now())
WHERE collection='checks' AND body->>'status' IN ('queued','running');

UPDATE dc_routing_authoring
SET body = body || jsonb_build_object('status', 'error', 'running', false, 'finishedAt', now(),
    'error', 'Crawl was interrupted by service restart')
WHERE collection='crawl' AND body->>'status'='running';
