INSERT INTO dc_workspace (id, config, embedding_key, chat_key)
SELECT 1, jsonb_build_object(
    'researchers', COALESCE((SELECT jsonb_agg(jsonb_build_object(
        'id', r.id, 'name', r.name, 'description', r.description, 'keywords', r.keywords,
        'enabled', r.enabled, 'type', r.type, 'config', r.config, 'groupId', COALESCE(r.group_id, 1),
        'router', r.router, 'routing', to_jsonb(r)->'routing',
        'defaultProcedureId', r.default_procedure_id,
        'procedureIds', COALESCE((SELECT jsonb_agg(p.procedure_id ORDER BY p.position, p.procedure_id)
          FROM researcher_procedures p WHERE p.researcher_id = r.id), '[]')) ORDER BY r.id) FROM researchers r), '[]'),
    'procedures', COALESCE((SELECT jsonb_agg(jsonb_build_object(
        'id', id, 'name', name, 'enabled', enabled, 'steps', steps, 'impacts', impacts,
        'appliesWhen', applies_when, 'outputFormat', output_format) ORDER BY id) FROM procedures), '[]'),
    'routers', COALESCE((SELECT jsonb_agg(jsonb_build_object('id', id, 'name', name, 'stage', stage) ORDER BY id) FROM routers), '[]'),
    'groups', COALESCE((SELECT jsonb_agg(jsonb_build_object('id', id, 'name', name, 'description', description,
        'routerId', router_id, 'procedureRouterId', procedure_router_id) ORDER BY id) FROM researcher_groups), '[]'),
    'routing', COALESCE((SELECT pipeline FROM router_config WHERE id=1), '{}'),
    'writers', COALESCE((SELECT jsonb_agg(jsonb_build_object('id', id, 'name', name, 'engine', engine,
        'mode', mode, 'prompt', prompt, 'active', active) ORDER BY id) FROM writers), '[]'),
    'plan', COALESCE((SELECT config FROM plan_config WHERE id=1), '{}'),
    'ai', COALESCE((SELECT jsonb_build_object(
        'embedding', jsonb_build_object('baseUrl', embedding_base_url, 'model', embedding_model),
        'chat', jsonb_build_object('baseUrl', chat_base_url, 'model', chat_model,
            'contextTokens', COALESCE((to_jsonb(ai_server)->>'chat_context_tokens')::int, 0)))
        FROM ai_server WHERE id=1), '{}')
), COALESCE((SELECT embedding_api_key FROM ai_server WHERE id=1), ''),
   COALESCE((SELECT chat_api_key FROM ai_server WHERE id=1), '')
ON CONFLICT (id) DO NOTHING;

INSERT INTO dc_legacy_sources (table_name)
SELECT t.table_name FROM (
    SELECT config->>'table' AS table_name FROM researchers WHERE type='pgvector'
    UNION
    SELECT table_name FROM dataset_builds WHERE status IN ('ready', 'succeeded', 'ok')
    UNION
    SELECT b.table_name FROM dataset_builds b JOIN datasets d ON d.active_build_id=b.id
) t
JOIN information_schema.tables s ON s.table_schema='public' AND s.table_name=t.table_name AND s.table_type='BASE TABLE'
WHERE t.table_name ~ '^[a-z_][a-z_0-9]{0,62}$'
  AND EXISTS (SELECT 1 FROM information_schema.columns c
    WHERE c.table_schema='public' AND c.table_name=t.table_name AND c.column_name='embedding' AND c.udt_name='vector')
ON CONFLICT DO NOTHING;
