INSERT INTO dc_imported_documents AS existing (id, revision, title, body, origin)
SELECT id, revision, title, body, origin FROM copied_sources
ON CONFLICT (id) DO UPDATE SET
    revision = EXCLUDED.revision, title = EXCLUDED.title, body = EXCLUDED.body, origin = EXCLUDED.origin
WHERE (existing.revision, existing.title, existing.body, existing.origin)
      IS DISTINCT FROM (EXCLUDED.revision, EXCLUDED.title, EXCLUDED.body, EXCLUDED.origin);

DO $$
BEGIN
    IF EXISTS (
        SELECT id, revision, title, body, origin FROM copied_sources
        EXCEPT
        SELECT id, revision, title, body, origin FROM dc_imported_documents
    ) THEN
        RAISE EXCEPTION 'Search projection differs from the source export';
    END IF;
END $$;
SELECT split_part(id, '.', 2) AS source, count(*) FROM copied_sources GROUP BY 1 ORDER BY 1;
