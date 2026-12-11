CREATE TABLE agent_steps (
    tenant_id uuid NOT NULL REFERENCES tenants (id) ON DELETE CASCADE,
    run_id uuid NOT NULL REFERENCES runs (id) ON DELETE CASCADE,
    node_id text NOT NULL,
    attempt integer NOT NULL,
    item_index integer NOT NULL,
    ordinal integer NOT NULL,
    step jsonb NOT NULL,
    recorded_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (run_id, node_id, attempt, item_index, ordinal)
);

ALTER TABLE runs ADD COLUMN has_agent_steps boolean NOT NULL DEFAULT false;

CREATE FUNCTION apply_agent_data_policy() RETURNS trigger AS $$
BEGIN
    IF NEW.data_policy = 'none' OR (NEW.data_policy = 'on_error' AND NEW.status = 'succeeded') THEN
        DELETE FROM agent_steps WHERE tenant_id = NEW.tenant_id AND run_id = NEW.id;
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER runs_apply_agent_data_policy
    AFTER UPDATE OF status ON runs
    FOR EACH ROW WHEN (NEW.has_agent_steps AND OLD.status IS DISTINCT FROM NEW.status
        AND NEW.status IN ('succeeded', 'failed', 'cancelled'))
    EXECUTE FUNCTION apply_agent_data_policy();

CREATE TABLE ai_memory (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    tenant_id uuid NOT NULL REFERENCES tenants (id) ON DELETE CASCADE,
    flow_id uuid NOT NULL REFERENCES flows (id) ON DELETE CASCADE,
    node_id text NOT NULL,
    session_key text NOT NULL,
    run_id uuid NOT NULL,
    item_index integer NOT NULL,
    messages jsonb NOT NULL,
    UNIQUE (run_id, node_id, item_index)
);

CREATE INDEX ai_memory_session_idx
    ON ai_memory (tenant_id, flow_id, node_id, session_key, id DESC);

CREATE TABLE ai_vectors (
    tenant_id uuid NOT NULL REFERENCES tenants (id) ON DELETE CASCADE,
    collection text NOT NULL,
    id text NOT NULL,
    embedding real[] NOT NULL,
    metadata jsonb NOT NULL,
    PRIMARY KEY (tenant_id, collection, id)
);
