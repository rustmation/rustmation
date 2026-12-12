LOCK TABLE tenants IN SHARE ROW EXCLUSIVE MODE;

CREATE TABLE internal_table_views (
    tenant_id uuid NOT NULL,
    table_id uuid NOT NULL,
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    name text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    filters jsonb NOT NULL CHECK (jsonb_typeof(filters) = 'array'),
    PRIMARY KEY (tenant_id, table_id, id),
    FOREIGN KEY (tenant_id, table_id) REFERENCES internal_tables (tenant_id, id) ON DELETE CASCADE
) PARTITION BY LIST (tenant_id);

CREATE UNIQUE INDEX internal_table_views_name ON internal_table_views (tenant_id, table_id, lower(name));

DO $$
DECLARE
    app_schema name := current_schema();
    part record;
BEGIN
    FOR part IN
        SELECT n.nspname AS tenant_schema, pg_get_expr(c.relpartbound, c.oid) AS bounds
        FROM pg_inherits i
        JOIN pg_class c ON c.oid = i.inhrelid
        JOIN pg_namespace n ON n.oid = c.relnamespace
        WHERE i.inhparent = format('%I.internal_tables', app_schema)::regclass
    LOOP
        EXECUTE format('CREATE TABLE %I.internal_table_views PARTITION OF %I.internal_table_views %s',
            part.tenant_schema, app_schema, part.bounds);
    END LOOP;
END
$$;
