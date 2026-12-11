LOCK TABLE tenants IN SHARE ROW EXCLUSIVE MODE;

CREATE TYPE approval_status AS ENUM ('pending', 'approved', 'rejected', 'timeout', 'closed');

CREATE TABLE run_approvals (
    tenant_id uuid NOT NULL,
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    run_id uuid NOT NULL,
    node_id text NOT NULL,
    approver_id uuid NOT NULL,
    prompt text NOT NULL CHECK (octet_length(prompt) BETWEEN 1 AND 2048),
    created_at timestamptz NOT NULL DEFAULT statement_timestamp(),
    expires_at timestamptz NOT NULL,
    status approval_status NOT NULL DEFAULT 'pending' CHECK (status <> 'closed'),
    decided_by uuid,
    decided_at timestamptz,
    PRIMARY KEY (tenant_id, id),
    UNIQUE (tenant_id, run_id, node_id),
    FOREIGN KEY (tenant_id, run_id) REFERENCES runs (tenant_id, id) ON DELETE CASCADE,
    CHECK ((status = 'pending') = (decided_at IS NULL)),
    CHECK ((status IN ('approved', 'rejected')) = (decided_by IS NOT NULL))
) PARTITION BY LIST (tenant_id);

CREATE INDEX run_approvals_inbox
    ON run_approvals (tenant_id, approver_id, created_at DESC, id DESC);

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
        EXECUTE format('CREATE TABLE %I.run_approvals PARTITION OF %I.run_approvals %s',
            partition.tenant_schema, app_schema, partition.bounds);
    END LOOP;
END
$$;
