-- Drain callers of the old allocator before changing how sequence numbers are assigned.
LOCK TABLE runs IN EXCLUSIVE MODE;

-- Callers already hold the run row lock (checkpoint, explicit append, or
-- status transition). Use the segment index for the next sequence; write a
-- budget row only when an attempted append would exceed the cap.
CREATE OR REPLACE FUNCTION rustmation_append_trace(
    tenant UUID, run UUID, generation INTEGER, node TEXT, try_number INTEGER,
    timing JSONB, is_pause BOOLEAN
) RETURNS VOID LANGUAGE plpgsql AS $$
DECLARE
    next_sequence INTEGER;
BEGIN
    SELECT sequence + 1 INTO next_sequence
      FROM run_trace_segments
     WHERE tenant_id = tenant AND run_id = run
     ORDER BY sequence DESC
     LIMIT 1;
    next_sequence := coalesce(next_sequence, 1);

    IF next_sequence <= 2000 THEN
        INSERT INTO run_trace_segments
            (tenant_id, run_id, sequence, claim, node_id, attempt, phases, pause)
        VALUES (tenant, run, next_sequence, generation, node, try_number, timing, is_pause);
    ELSE
        INSERT INTO run_trace_budget AS budget (tenant_id, run_id, allocated)
        VALUES (tenant, run, 2001)
        ON CONFLICT (tenant_id, run_id) DO UPDATE SET allocated = 2001
            WHERE budget.allocated < 2001;
    END IF;
END;
$$;
