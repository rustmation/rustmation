LOCK TABLE tenants IN SHARE ROW EXCLUSIVE MODE;

-- A null name is the last selection; a non-null name is a saved view.
CREATE TABLE flow_list_views (
    tenant_id uuid NOT NULL,
    user_id uuid NOT NULL,
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    name text,
    state bytea NOT NULL CHECK (octet_length(state) <= 8192),
    PRIMARY KEY (tenant_id, user_id, id),
    UNIQUE NULLS NOT DISTINCT (tenant_id, user_id, name)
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
        EXECUTE format('CREATE TABLE %I.flow_list_views PARTITION OF %I.flow_list_views %s',
            partition.tenant_schema, app_schema, partition.bounds);
    END LOOP;
END
$$;

ALTER TABLE flow_list_views ADD FOREIGN KEY (tenant_id, user_id)
    REFERENCES memberships (tenant_id, user_id) ON DELETE CASCADE;
