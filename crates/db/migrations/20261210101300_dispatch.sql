-- Scheduling state is shared by every worker. Updating non-key columns does
-- not block the key-share locks taken by inserts for a tenant.
ALTER TABLE tenants ADD COLUMN last_dispatched_at timestamptz;
ALTER TABLE tenant_settings ADD COLUMN max_concurrent_runs integer CHECK (max_concurrent_runs > 0);

ALTER TABLE runs ADD COLUMN priority smallint GENERATED ALWAYS AS (
    CASE
        WHEN mode = 'manual' AND retry_of IS NULL THEN 0
        WHEN attempts > 0 OR retry_of IS NOT NULL THEN 3
        WHEN response_mode IN ('when_finished', 'respond') THEN 1
        ELSE 2
    END
) STORED;

CREATE INDEX runs_dispatch_idx ON runs (tenant_id, priority, run_after, id)
    WHERE status IN ('queued', 'waiting');
CREATE INDEX runs_dispatch_running_idx ON runs (tenant_id, flow_id)
    WHERE status = 'running';

-- A small update/delete batch remains compatible with per-tenant retention and
-- foreign keys. A large terminal history should not delay vacuum of queue rows.
ALTER TABLE runs SET (autovacuum_vacuum_scale_factor = 0.02, autovacuum_analyze_scale_factor = 0.02);
ALTER TABLE node_runs SET (autovacuum_vacuum_scale_factor = 0.05);
ALTER TABLE node_run_outputs SET (autovacuum_vacuum_scale_factor = 0.05);

CREATE TABLE webhook_request_windows (
    tenant_id uuid NOT NULL,
    flow_id uuid NOT NULL,
    node_id text NOT NULL,
    started_at timestamptz NOT NULL,
    accepted integer NOT NULL,
    PRIMARY KEY (tenant_id, flow_id, node_id),
    FOREIGN KEY (tenant_id, flow_id) REFERENCES flows (tenant_id, id) ON DELETE CASCADE
);

CREATE VIEW dispatchable_runs AS
SELECT r.id, r.tenant_id, r.flow_id, r.priority, r.run_after
FROM runs r
WHERE r.status IN ('queued', 'waiting') AND (
    r.run_after <= now()
    OR (r.awaiting_node IS NOT NULL AND NOT EXISTS (
        SELECT 1 FROM subflow_calls c WHERE c.parent_run_id = r.id
          AND c.tenant_id = r.tenant_id AND c.node_id = r.awaiting_node
          AND c.attempt = r.awaiting_attempt AND c.status IS NULL
    ))
);

-- Called as part of the claiming statement. Candidate selection is optimistic
-- across tenants, but the per-tenant lock and fresh reads inside this volatile
-- function make concurrency checks exact across worker replicas.
CREATE FUNCTION dispatch_next_run() RETURNS uuid LANGUAGE plpgsql VOLATILE AS $$
DECLARE
    candidate uuid;
    tenant_limit integer;
    selected_run uuid;
BEGIN
    FOR candidate IN
        SELECT t.id FROM tenants t
        WHERE EXISTS (SELECT 1 FROM dispatchable_runs r WHERE r.tenant_id = t.id)
        ORDER BY t.last_dispatched_at NULLS FIRST, t.id
    LOOP
        PERFORM 1 FROM tenants t WHERE t.id = candidate FOR NO KEY UPDATE SKIP LOCKED;
        IF NOT FOUND THEN
            CONTINUE;
        END IF;

        SELECT max_concurrent_runs INTO tenant_limit FROM tenant_settings WHERE tenant_id = candidate;
        IF tenant_limit IS NOT NULL AND (
            SELECT count(*) FROM runs WHERE tenant_id = candidate AND status = 'running'
        ) >= tenant_limit THEN
            CONTINUE;
        END IF;

        SELECT r.id INTO selected_run
        FROM dispatchable_runs r
        JOIN flows f ON f.tenant_id = r.tenant_id AND f.id = r.flow_id
        WHERE r.tenant_id = candidate AND (
            f.settings->>'max_concurrent_runs' IS NULL OR (
                SELECT count(*) FROM runs active
                WHERE active.tenant_id = r.tenant_id AND active.flow_id = r.flow_id AND active.status = 'running'
            ) < (f.settings->>'max_concurrent_runs')::integer
        )
        ORDER BY r.priority, r.run_after, r.id
        FOR UPDATE OF r SKIP LOCKED LIMIT 1;
        IF FOUND THEN
            UPDATE tenants SET last_dispatched_at = clock_timestamp() WHERE id = candidate;
            RETURN selected_run;
        END IF;
    END LOOP;
    RETURN NULL;
END;
$$;
