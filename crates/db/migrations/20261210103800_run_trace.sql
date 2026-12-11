LOCK TABLE tenants IN SHARE ROW EXCLUSIVE MODE;

ALTER TABLE runs ADD COLUMN trace_detail BOOLEAN NOT NULL DEFAULT false;
ALTER TABLE node_runs ADD COLUMN reused_from UUID;

CREATE TABLE run_trace_budget (
    tenant_id UUID NOT NULL,
    run_id UUID NOT NULL,
    allocated INTEGER NOT NULL,
    PRIMARY KEY (tenant_id, run_id),
    FOREIGN KEY (tenant_id, run_id) REFERENCES runs (tenant_id, id) ON DELETE CASCADE
) PARTITION BY LIST (tenant_id);

CREATE TABLE run_trace_segments (
    tenant_id UUID NOT NULL,
    run_id UUID NOT NULL,
    sequence INTEGER NOT NULL,
    claim INTEGER NOT NULL,
    node_id TEXT NOT NULL,
    attempt INTEGER NOT NULL,
    phases JSONB NOT NULL,
    pause BOOLEAN NOT NULL DEFAULT false,
    PRIMARY KEY (tenant_id, run_id, sequence),
    FOREIGN KEY (tenant_id, run_id) REFERENCES runs (tenant_id, id) ON DELETE CASCADE
) PARTITION BY LIST (tenant_id);

DO $$
DECLARE
    app_schema name := current_schema();
    partition record;
BEGIN
    FOR partition IN
        SELECT n.nspname AS tenant_schema, pg_get_expr(c.relpartbound, c.oid) AS bounds
        FROM pg_inherits i
        JOIN pg_class c ON c.oid = i.inhrelid
        JOIN pg_namespace n ON n.oid = c.relnamespace
        WHERE i.inhparent = format('%I.flows', app_schema)::regclass
    LOOP
        EXECUTE format('CREATE TABLE %I.run_trace_budget PARTITION OF %I.run_trace_budget %s',
            partition.tenant_schema, app_schema, partition.bounds);
        EXECUTE format('CREATE TABLE %I.run_trace_segments PARTITION OF %I.run_trace_segments %s',
            partition.tenant_schema, app_schema, partition.bounds);
    END LOOP;
END
$$;

-- The final counter value marks truncation without allocating another segment.
CREATE FUNCTION rustmation_append_trace(
    tenant UUID, run UUID, generation INTEGER, node TEXT, try_number INTEGER,
    timing JSONB, is_pause BOOLEAN
) RETURNS VOID LANGUAGE SQL AS $$
    WITH next AS (
        INSERT INTO run_trace_budget AS budget (tenant_id, run_id, allocated)
        VALUES (tenant, run, 1)
        ON CONFLICT (tenant_id, run_id)
        DO UPDATE SET allocated = budget.allocated + 1 WHERE budget.allocated < 2001
        RETURNING allocated
    )
    INSERT INTO run_trace_segments
        (tenant_id, run_id, sequence, claim, node_id, attempt, phases, pause)
    SELECT tenant, run, allocated, generation, node, try_number, timing, is_pause
    FROM next WHERE allocated <= 2000;
$$;

CREATE FUNCTION rustmation_trace_run_transition() RETURNS TRIGGER LANGUAGE plpgsql AS $$
DECLARE
    waiting_node text;
    waiting_attempt integer;
    waiting_kind text;
    eligible_at timestamptz;
BEGIN
    IF NEW.status = 'waiting' THEN
        SELECT node_id, attempts,
               CASE WHEN NEW.awaiting_node IS NOT NULL THEN 'child_run'
                    WHEN retry_at IS NOT NULL THEN 'retry'
                    ELSE 'wait' END,
               CASE WHEN NEW.awaiting_node IS NULL THEN coalesce(retry_at, resume_at) END
          INTO waiting_node, waiting_attempt, waiting_kind, eligible_at
          FROM node_runs
         WHERE tenant_id = NEW.tenant_id AND run_id = NEW.id AND status = 'waiting'
           AND (NEW.awaiting_node IS NULL OR node_id = NEW.awaiting_node)
         ORDER BY updated_at DESC LIMIT 1;
        IF waiting_node IS NOT NULL THEN
            PERFORM rustmation_append_trace(
                NEW.tenant_id, NEW.id, NEW.attempts, waiting_node, waiting_attempt,
                jsonb_build_array(jsonb_build_object(
                    'phase', waiting_kind, 'start_at', clock_timestamp(), 'eligible_at', eligible_at
                )), true
            );
        END IF;
    ELSIF OLD.status = 'waiting' THEN
        UPDATE run_trace_segments
           SET phases = jsonb_build_array(
               phases->0 || jsonb_build_object('end_at', coalesce(NEW.finished_at, clock_timestamp()))
               || CASE WHEN OLD.awaiting_node IS NULL THEN '{}'::jsonb
                       ELSE jsonb_build_object('eligible_at', OLD.run_after) END
           )
         WHERE tenant_id = NEW.tenant_id AND run_id = NEW.id AND claim = OLD.attempts AND pause
           AND phases->0->>'end_at' IS NULL;
    END IF;
    RETURN NULL;
END;
$$;

CREATE TRIGGER runs_trace_transition
    AFTER UPDATE OF status ON runs
    FOR EACH ROW WHEN (NEW.trace_detail AND OLD.status IS DISTINCT FROM NEW.status
                       AND (NEW.status = 'waiting' OR OLD.status = 'waiting'))
    EXECUTE FUNCTION rustmation_trace_run_transition();
