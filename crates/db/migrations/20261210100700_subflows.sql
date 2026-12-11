ALTER TABLE runs
    ADD COLUMN parent_run_id uuid REFERENCES runs (id) ON DELETE SET NULL,
    ADD COLUMN parent_node_id text,
    ADD COLUMN parent_ordinal integer,
    ADD COLUMN depth smallint NOT NULL DEFAULT 0 CHECK (depth BETWEEN 0 AND 10),
    ADD COLUMN awaited_by_parent boolean NOT NULL DEFAULT false,
    ADD COLUMN has_subflows boolean NOT NULL DEFAULT false,
    ADD COLUMN awaiting_node text,
    ADD COLUMN awaiting_attempt integer;

CREATE INDEX runs_parent_idx ON runs (parent_run_id, parent_node_id, created_at, parent_ordinal)
    WHERE parent_run_id IS NOT NULL;

CREATE TABLE subflow_calls (
    tenant_id uuid NOT NULL REFERENCES tenants (id) ON DELETE CASCADE,
    parent_run_id uuid NOT NULL REFERENCES runs (id) ON DELETE CASCADE,
    node_id text NOT NULL,
    attempt integer NOT NULL,
    ordinal integer NOT NULL,
    child_run_id uuid NOT NULL UNIQUE,
    -- NULL means the child is still active. The result can outlive pruning of the child.
    status run_status,
    error text,
    output jsonb,
    output_bytes integer NOT NULL DEFAULT 0,
    wait boolean NOT NULL,
    PRIMARY KEY (parent_run_id, node_id, attempt, ordinal)
);

CREATE INDEX subflow_calls_pending_idx ON subflow_calls (parent_run_id, node_id, attempt)
    WHERE status IS NULL;

CREATE FUNCTION collect_subflow_result() RETURNS trigger AS $$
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
             WHERE n.run_id = NEW.id AND n.status = 'succeeded'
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

-- BEFORE captures the last output before the normal AFTER retention trigger removes it.
-- It never acquires the parent run's row lock.
CREATE TRIGGER runs_collect_subflow_result
    BEFORE UPDATE OF status ON runs
    FOR EACH ROW WHEN (OLD.status IS DISTINCT FROM NEW.status
        AND NEW.status IN ('succeeded', 'failed', 'cancelled')
        AND (NEW.parent_run_id IS NOT NULL OR NEW.has_subflows))
    EXECUTE FUNCTION collect_subflow_result();

CREATE FUNCTION lose_subflow_run() RETURNS trigger AS $$
BEGIN
    UPDATE subflow_calls SET status = 'failed', error = 'child run was deleted'
      WHERE child_run_id = OLD.id AND tenant_id = OLD.tenant_id AND status IS NULL;
    RETURN OLD;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER runs_lose_subflow_run
    BEFORE DELETE ON runs
    FOR EACH ROW WHEN (OLD.parent_run_id IS NOT NULL AND OLD.finished_at IS NULL)
    EXECUTE FUNCTION lose_subflow_run();
