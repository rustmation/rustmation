ALTER TABLE runs
    ADD COLUMN history_run_id uuid,
    ADD COLUMN history_node_id text,
    ADD COLUMN history_test boolean NOT NULL DEFAULT false,
    ADD COLUMN breakpoint_nodes text[],
    ADD COLUMN breakpoint_continues integer NOT NULL DEFAULT 0,
    ADD COLUMN breakpoint_pause_id uuid,
    ADD COLUMN breakpoint_node text,
    ADD COLUMN breakpoint_expires_at timestamptz;

CREATE INDEX runs_expiring_breakpoints
    ON runs (breakpoint_expires_at)
    WHERE breakpoint_pause_id IS NOT NULL AND status = 'waiting';

CREATE FUNCTION rustmation_trace_breakpoint() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM rustmation_append_trace(
        NEW.tenant_id, NEW.id, NEW.attempts, NEW.breakpoint_node, 0,
        jsonb_build_array(jsonb_build_object(
            'phase', 'breakpoint', 'start_at', clock_timestamp()
        )), true
    );
    RETURN NULL;
END;
$$;

CREATE TRIGGER runs_trace_breakpoint
    AFTER UPDATE OF breakpoint_pause_id ON runs
    FOR EACH ROW WHEN (NEW.breakpoint_pause_id IS NOT NULL AND NEW.trace_detail
                       AND OLD.breakpoint_pause_id IS DISTINCT FROM NEW.breakpoint_pause_id)
    EXECUTE FUNCTION rustmation_trace_breakpoint();
