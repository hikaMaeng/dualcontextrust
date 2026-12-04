\set ON_ERROR_STOP on
BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY;
SELECT format($copy$
COPY (
    SELECT %L || id::text,
           md5(row(title, body, source_id)::text),
           title, body, NULLIF(source_id, '')
    FROM public.%I
    WHERE btrim(body) <> ''
    ORDER BY id
) TO STDOUT WITH (FORMAT csv)
$copy$, 'legacy.dataset.' || tablename || '.', tablename)
FROM pg_tables
WHERE schemaname = 'public' AND left(tablename, 3) = 'ds_'
ORDER BY tablename
\gexec
COPY (
    SELECT 'legacy.crawl.' || c.researcher_id || '.' || md5(c.url) || '.' || c.idx,
           md5(row(p.title, c.text, c.url)::text),
           coalesce(nullif(p.title, ''), c.url), c.text, c.url
    FROM public.crawl_chunks c
    LEFT JOIN public.crawl_pages p USING (researcher_id, url)
    WHERE btrim(c.text) <> ''
    ORDER BY c.researcher_id, c.url, c.idx
) TO STDOUT WITH (FORMAT csv);
ROLLBACK;
