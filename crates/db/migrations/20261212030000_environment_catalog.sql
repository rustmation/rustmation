LOCK TABLE tenants IN SHARE ROW EXCLUSIVE MODE;
-- Keep old variable writes from racing the initial catalog backfill.
LOCK TABLE environment_variables IN SHARE ROW EXCLUSIVE MODE;

CREATE TABLE environments (
    tenant_id uuid NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    name text NOT NULL,
    PRIMARY KEY (tenant_id, name)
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
        EXECUTE format('CREATE TABLE %I.environments PARTITION OF %I.environments %s',
            partition.tenant_schema, app_schema, partition.bounds);
    END LOOP;
END
$$;

-- Older clients can still assign an environment directly. Discover those
-- names without reading immutable history or changing execution lookups.
CREATE VIEW referenced_environments AS
    SELECT tenant_id, environment AS name FROM environment_variables
    UNION ALL
    SELECT tenant_id, settings->>'environment' FROM flows
    UNION ALL
    SELECT f.tenant_id, v.settings->>'environment'
    FROM flows f
    JOIN flow_versions v
      ON (v.tenant_id, v.flow_id, v.version) = (f.tenant_id, f.id, f.published_version)
    UNION ALL
    SELECT tenant_id, environment FROM git_sync_config
    UNION ALL
    SELECT tenant_id, environment FROM flow_package_releases WHERE NOT is_test AND NOT removed;

INSERT INTO environments (tenant_id, name)
SELECT DISTINCT tenant_id, name FROM referenced_environments
WHERE name <> '' AND name <> 'default';
