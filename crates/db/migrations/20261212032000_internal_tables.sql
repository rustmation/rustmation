LOCK TABLE tenants IN SHARE ROW EXCLUSIVE MODE;

CREATE TABLE internal_tables (
    tenant_id uuid NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    name text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    revision integer NOT NULL DEFAULT 1,
    next_column integer NOT NULL DEFAULT 1,
    row_count integer NOT NULL DEFAULT 0 CHECK (row_count BETWEEN 0 AND 100000),
    PRIMARY KEY (tenant_id, id)
) PARTITION BY LIST (tenant_id);

CREATE UNIQUE INDEX internal_tables_name ON internal_tables (tenant_id, lower(name));

CREATE TABLE internal_table_columns (
    tenant_id uuid NOT NULL,
    table_id uuid NOT NULL,
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    name text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    key text NOT NULL,
    position integer NOT NULL,
    kind text NOT NULL CHECK (kind IN (
        'int', 'bigint', 'float', 'boolean', 'varchar', 'text', 'json',
        'date', 'datetime', 'timestamp', 'time', 'money', 'link'
    )),
    length integer CHECK (length BETWEEN 1 AND 4096),
    target_table uuid,
    label_column uuid,
    PRIMARY KEY (tenant_id, table_id, id),
    UNIQUE (tenant_id, table_id, position),
    FOREIGN KEY (tenant_id, table_id) REFERENCES internal_tables (tenant_id, id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, target_table) REFERENCES internal_tables (tenant_id, id) ON DELETE RESTRICT,
    CHECK ((kind = 'varchar') = (length IS NOT NULL)),
    CHECK ((kind = 'link') = (target_table IS NOT NULL)),
    CHECK (label_column IS NULL OR kind = 'link'),
    CHECK (target_table IS DISTINCT FROM table_id)
) PARTITION BY LIST (tenant_id);

CREATE UNIQUE INDEX internal_table_columns_name ON internal_table_columns (tenant_id, table_id, lower(name));
CREATE INDEX internal_table_columns_target ON internal_table_columns (tenant_id, target_table)
    WHERE target_table IS NOT NULL;

-- Store permissions with exact immutable definitions, and draft permissions
-- with run snapshots. Existing workflows have neither and fail closed.
ALTER TABLE flow_versions ADD COLUMN internal_table_access smallint NOT NULL DEFAULT 0;
ALTER TABLE flow_versions ADD COLUMN internal_table_actor uuid;
ALTER TABLE runs ADD COLUMN internal_table_access smallint NOT NULL DEFAULT 0;
ALTER TABLE runs ADD COLUMN internal_table_actor uuid;
ALTER TABLE webhook_listeners ADD COLUMN internal_table_access smallint NOT NULL DEFAULT 0;
ALTER TABLE webhook_listeners ADD COLUMN internal_table_actor uuid;

DO $$
DECLARE
    app_schema name := current_schema();
    part record;
    parent text;
BEGIN
    FOR part IN
        SELECT n.nspname AS tenant_schema, pg_get_expr(c.relpartbound, c.oid) AS bounds
        FROM pg_inherits i
        JOIN pg_class c ON c.oid = i.inhrelid
        JOIN pg_namespace n ON n.oid = c.relnamespace
        WHERE i.inhparent = format('%I.flows', app_schema)::regclass
    LOOP
        FOREACH parent IN ARRAY ARRAY['internal_tables', 'internal_table_columns']
        LOOP
            EXECUTE format('CREATE TABLE %I.%I PARTITION OF %I.%I %s',
                part.tenant_schema, parent, app_schema, parent, part.bounds);
        END LOOP;
    END LOOP;
END
$$;
