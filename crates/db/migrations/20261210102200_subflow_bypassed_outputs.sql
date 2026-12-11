CREATE OR REPLACE FUNCTION collect_subflow_result() RETURNS trigger AS $$
DECLARE
    result jsonb;
    bytes integer;
BEGIN
    IF NEW.awaited_by_parent AND EXISTS (
        SELECT 1 FROM subflow_calls WHERE child_run_id = NEW.id AND tenant_id = NEW.tenant_id AND wait
    ) THEN
        IF NEW.status = 'succeeded' THEN
            SELECT o.items, o.size_bytes INTO result, bytes
              FROM node_runs n
              LEFT JOIN LATERAL (
                  SELECT items, size_bytes FROM node_run_outputs
                   WHERE run_id = n.run_id AND node_id = n.node_id
                   ORDER BY (port = 'main') DESC, port LIMIT 1
              ) o ON true
             WHERE n.run_id = NEW.id
               AND (n.status = 'succeeded' OR (n.status = 'skipped' AND o.items IS NOT NULL))
             ORDER BY n.finished_at DESC, n.node_id DESC LIMIT 1;
        END IF;
    END IF;
    IF NEW.parent_run_id IS NOT NULL THEN
        UPDATE subflow_calls SET status = NEW.status, error = NEW.error,
            output = CASE WHEN wait THEN result END,
            output_bytes = CASE WHEN wait THEN coalesce(bytes, 0) ELSE 0 END
          WHERE child_run_id = NEW.id AND tenant_id = NEW.tenant_id;
        IF NEW.awaited_by_parent THEN
            PERFORM pg_notify('runs_queued', NEW.parent_run_id::text);
        END IF;
    END IF;
    IF NEW.has_subflows THEN
        UPDATE subflow_calls SET wait = false, output = NULL, output_bytes = 0
         WHERE parent_run_id = NEW.id AND tenant_id = NEW.tenant_id AND wait;
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;
