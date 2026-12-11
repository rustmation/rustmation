LOCK TABLE tenants IN SHARE ROW EXCLUSIVE MODE;

CREATE TABLE mcp_workflow_endpoints (
    tenant_id uuid NOT NULL REFERENCES tenants (id) ON DELETE CASCADE,
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    name text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 120),
    revision bigint NOT NULL DEFAULT 1 CHECK (revision > 0),
    published boolean NOT NULL DEFAULT true,
    tools jsonb NOT NULL CHECK (jsonb_typeof(tools) = 'array' AND jsonb_array_length(tools) <= 16),
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (tenant_id, id)
) PARTITION BY LIST (tenant_id);

CREATE TABLE mcp_workflow_tokens (
    tenant_id uuid NOT NULL,
    endpoint_id uuid NOT NULL,
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    name text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 120),
    token_hash bytea NOT NULL CHECK (octet_length(token_hash) = 32),
    created_at timestamptz NOT NULL DEFAULT now(),
    expires_at timestamptz NOT NULL,
    revoked_at timestamptz,
    PRIMARY KEY (tenant_id, endpoint_id, id),
    UNIQUE (tenant_id, endpoint_id, token_hash),
    FOREIGN KEY (tenant_id, endpoint_id) REFERENCES mcp_workflow_endpoints (tenant_id, id) ON DELETE CASCADE
) PARTITION BY LIST (tenant_id);

CREATE TABLE mcp_workflow_calls (
    tenant_id uuid NOT NULL,
    run_id uuid NOT NULL,
    endpoint_id uuid NOT NULL,
    token_id uuid NOT NULL,
    result_node text NOT NULL,
    result_port text NOT NULL,
    result jsonb,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (tenant_id, run_id),
    FOREIGN KEY (tenant_id, run_id) REFERENCES runs (tenant_id, id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, endpoint_id, token_id)
        REFERENCES mcp_workflow_tokens (tenant_id, endpoint_id, id) ON DELETE CASCADE
) PARTITION BY LIST (tenant_id);

CREATE INDEX mcp_workflow_calls_rate ON mcp_workflow_calls (tenant_id, endpoint_id, created_at);
CREATE INDEX mcp_workflow_calls_result_expiry ON mcp_workflow_calls (created_at) WHERE result IS NOT NULL;

DO $$
DECLARE
    app_schema name := current_schema();
    partition record;
    parent text;
BEGIN
    FOR partition IN
        SELECT n.nspname AS tenant_schema, pg_get_expr(c.relpartbound, c.oid) AS bounds
        FROM pg_inherits i
        JOIN pg_class c ON c.oid = i.inhrelid
        JOIN pg_namespace n ON n.oid = c.relnamespace
        WHERE i.inhparent = format('%I.flows', app_schema)::regclass
    LOOP
        FOREACH parent IN ARRAY ARRAY['mcp_workflow_endpoints', 'mcp_workflow_tokens', 'mcp_workflow_calls'] LOOP
            EXECUTE format('CREATE TABLE %I.%I PARTITION OF %I.%I %s',
                partition.tenant_schema, parent, app_schema, parent, partition.bounds);
        END LOOP;
    END LOOP;
END
$$;
