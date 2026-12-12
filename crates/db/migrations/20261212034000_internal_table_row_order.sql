-- Coordinate with catalog locks taken by row and schema operations. Legacy
-- rows share position zero and keep their previous order by ID.
LOCK TABLE internal_tables IN EXCLUSIVE MODE;

DO $$
DECLARE
    backing record;
    link record;
    relation text;
    index_name text;
    column_name text;
BEGIN
    FOR backing IN
        SELECT t.tenant_id, t.id, n.nspname AS tenant_schema
        FROM internal_tables t
        JOIN pg_class c ON c.oid = t.tableoid
        JOIN pg_namespace n ON n.oid = c.relnamespace
    LOOP
        relation := format('%I.%I', backing.tenant_schema, 'it_' || replace(backing.id::text, '-', ''));
        EXECUTE format('ALTER TABLE %s ADD COLUMN row_position bigint NOT NULL DEFAULT 0', relation);
        EXECUTE format('ALTER TABLE %s ALTER COLUMN row_position DROP DEFAULT', relation);
        EXECUTE format('ALTER TABLE %s ALTER COLUMN row_position ADD GENERATED ALWAYS AS IDENTITY', relation);
        EXECUTE format('CREATE INDEX ON %s (tenant_id, row_position, id)', relation);

        FOR link IN
            SELECT replace(id::text, '-', '') AS suffix FROM internal_table_columns
            WHERE tenant_id = backing.tenant_id AND table_id = backing.id AND kind = 'link'
        LOOP
            index_name := 'it_link_' || link.suffix;
            column_name := 'c_' || link.suffix;
            EXECUTE format('DROP INDEX %I.%I', backing.tenant_schema, index_name);
            EXECUTE format(
                'CREATE INDEX %I ON %s (tenant_id, %I, row_position, id) WHERE %I IS NOT NULL',
                index_name, relation, column_name, column_name);
        END LOOP;
    END LOOP;
END
$$;
