-- Runs execute a snapshot of the flow definition, so the editor can run an
-- unsaved canvas and past runs show the graph they actually ran.
ALTER TABLE runs
    ADD COLUMN definition        jsonb,
    ADD COLUMN mode              text NOT NULL DEFAULT 'trigger',   -- manual | trigger
    ADD COLUMN cancel_requested  boolean NOT NULL DEFAULT false;
UPDATE runs r SET definition = f.definition FROM flows f WHERE f.id = r.flow_id;
ALTER TABLE runs ALTER COLUMN definition SET NOT NULL;

-- Waiting runs (Wait node) are claimable again once run_after has passed.
DROP INDEX runs_queue_idx;
CREATE INDEX runs_queue_idx ON runs (run_after) WHERE status IN ('queued', 'waiting');
CREATE INDEX runs_stale_idx ON runs (heartbeat_at) WHERE status = 'running';

-- node_runs keeps per-node status and item counts only; item data moves to
-- node_run_outputs so status queries never touch large payloads.
ALTER TABLE node_runs
    DROP COLUMN output,
    DROP COLUMN branch,
    ADD COLUMN item_counts  jsonb NOT NULL DEFAULT '{}',   -- output port -> item count
    ADD COLUMN resume_at    timestamptz,                   -- set while waiting
    ADD COLUMN updated_at   timestamptz NOT NULL DEFAULT now();
UPDATE node_runs SET status = 'failed', error = coalesce(error, 'output discarded by migration')
WHERE status = 'running';

-- One row per non-empty output port of a node execution.
CREATE TABLE node_run_outputs (
    run_id      uuid NOT NULL,
    node_id     text NOT NULL,
    port        text NOT NULL,
    items       jsonb NOT NULL,           -- JSON array of items
    item_count  integer NOT NULL,
    size_bytes  integer NOT NULL,
    PRIMARY KEY (run_id, node_id, port),
    FOREIGN KEY (run_id, node_id) REFERENCES node_runs (run_id, node_id) ON DELETE CASCADE
);

-- Live updates for the editor: the payload is the run id only; listeners
-- re-read the (small) status rows. Item data is never sent.
CREATE FUNCTION notify_run_event() RETURNS trigger AS $$
BEGIN
    IF TG_TABLE_NAME = 'runs' THEN
        PERFORM pg_notify('run_events', NEW.id::text);
    ELSE
        PERFORM pg_notify('run_events', NEW.run_id::text);
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER node_runs_event_notify
    AFTER INSERT OR UPDATE ON node_runs
    FOR EACH ROW EXECUTE FUNCTION notify_run_event();

CREATE TRIGGER runs_event_notify
    AFTER UPDATE OF status ON runs
    FOR EACH ROW WHEN (OLD.status IS DISTINCT FROM NEW.status)
    EXECUTE FUNCTION notify_run_event();
