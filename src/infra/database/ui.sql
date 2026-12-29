-- Publish invalidations only. Readers fetch the current committed data with their own permissions.
CREATE OR REPLACE FUNCTION dc_ui_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    CASE TG_TABLE_NAME
        WHEN 'dc_runs' THEN
            PERFORM pg_notify('dc_ui', 'detail:' || NEW.id);
            IF (OLD.snapshot->>'termination' IS NULL) <> (NEW.snapshot->>'termination' IS NULL)
                OR OLD.failure IS DISTINCT FROM NEW.failure THEN
                PERFORM pg_notify('dc_ui', 'runs');
            END IF;
        WHEN 'dc_admin_runs' THEN
            IF TG_OP = 'INSERT' THEN
                PERFORM pg_notify('dc_ui', 'runs');
            ELSE
                PERFORM pg_notify('dc_ui', 'detail:' || NEW.run_id);
            END IF;
        WHEN 'dc_admin_deleted_runs' THEN
            PERFORM pg_notify('dc_ui', 'runs');
        WHEN 'dataset_builds' THEN
            PERFORM pg_notify('dc_ui', 'build:' || NEW.id);
        WHEN 'dc_routing_authoring' THEN
            PERFORM pg_notify('dc_ui', NEW.collection || ':' || NEW.id);
    END CASE;
    RETURN NULL;
END $$;

CREATE OR REPLACE TRIGGER dc_ui_run AFTER UPDATE OF snapshot, failure ON dc_runs
    FOR EACH ROW WHEN (NEW.request IS NOT NULL) EXECUTE FUNCTION dc_ui_changed();
CREATE OR REPLACE TRIGGER dc_ui_activity AFTER INSERT OR UPDATE OF activity, finished_at ON dc_admin_runs
    FOR EACH ROW EXECUTE FUNCTION dc_ui_changed();
CREATE OR REPLACE TRIGGER dc_ui_deleted AFTER INSERT ON dc_admin_deleted_runs
    FOR EACH STATEMENT EXECUTE FUNCTION dc_ui_changed();
CREATE OR REPLACE TRIGGER dc_ui_build AFTER INSERT OR UPDATE OF status, documents_read, chunks_made,
    vectors_stored, vectors_copied, documents_skipped, expected_documents, cancel_requested, error, usage
    ON dataset_builds FOR EACH ROW EXECUTE FUNCTION dc_ui_changed();
CREATE OR REPLACE TRIGGER dc_ui_author AFTER INSERT OR UPDATE OF body ON dc_routing_authoring
    FOR EACH ROW WHEN (NEW.collection IN ('checks','crawl')) EXECUTE FUNCTION dc_ui_changed();
