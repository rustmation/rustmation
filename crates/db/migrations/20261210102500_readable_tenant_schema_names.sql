-- Serialize the rename with tenant creation using the old provisioning code.
LOCK TABLE tenants IN SHARE ROW EXCLUSIVE MODE;

CREATE FUNCTION rustmation_choose_tenant_schema(app_schema name, tenant uuid, slug text) RETURNS name
LANGUAGE plpgsql SET search_path = pg_catalog AS $$
DECLARE
    stem text := trim(both '_' from regexp_replace(lower(slug COLLATE "C"), '[^a-z0-9_]', '_', 'g'));
    base text := 'tenant_' || coalesce(nullif(stem, ''), 'workspace');
    identifier_limit integer := current_setting('max_identifier_length')::integer;
    fingerprint text := substr(md5(app_schema::text || ':' || tenant::text), 1, 8);
    candidate text;
    suffix text;
    attempt integer := 0;
BEGIN
    -- Schema names are database-wide, even when two installations use
    -- different application schemas. Hold the lock through CREATE or RENAME.
    PERFORM pg_advisory_xact_lock(hashtextextended('rustmation.tenant_schema_names', 0));
    IF length(base) <= identifier_limit AND NOT EXISTS (
        SELECT 1 FROM pg_namespace WHERE nspname = base
    ) THEN
        RETURN base::name;
    END IF;

    LOOP
        suffix := '_' || fingerprint || CASE WHEN attempt = 0 THEN '' ELSE '_' || attempt::text END;
        candidate := left(base, identifier_limit - length(suffix)) || suffix;
        IF NOT EXISTS (SELECT 1 FROM pg_namespace WHERE nspname = candidate) THEN
            RETURN candidate::name;
        END IF;
        attempt := attempt + 1;
    END LOOP;
END
$$;

CREATE OR REPLACE FUNCTION rustmation_create_tenant_schema(app_schema name, tenant uuid) RETURNS void
LANGUAGE plpgsql SET search_path = pg_catalog AS $$
DECLARE
    tenant_slug text;
    tenant_schema name;
    parent name;
BEGIN
    EXECUTE format('SELECT slug FROM %I.tenants WHERE id = $1', app_schema)
        INTO STRICT tenant_slug USING tenant;
    EXECUTE format('SELECT %I.rustmation_choose_tenant_schema($1, $2, $3)', app_schema)
        INTO tenant_schema USING app_schema, tenant, tenant_slug;
    EXECUTE format('CREATE SCHEMA %I', tenant_schema);
    FOR parent IN
        SELECT c.relname FROM pg_partitioned_table p
        JOIN pg_class c ON c.oid = p.partrelid
        JOIN pg_namespace n ON n.oid = c.relnamespace
        JOIN pg_attribute a ON a.attrelid = c.oid AND a.attnum = p.partattrs[0]
        WHERE n.nspname = app_schema AND p.partstrat = 'l' AND p.partnatts = 1 AND a.attname = 'tenant_id'
        ORDER BY c.relname
    LOOP
        EXECUTE format(
            'CREATE TABLE %I.%I (LIKE %I.%I INCLUDING DEFAULTS INCLUDING GENERATED INCLUDING CONSTRAINTS
                INCLUDING STORAGE INCLUDING COMPRESSION, CHECK (tenant_id = %L))',
            tenant_schema, parent, app_schema, parent, tenant
        );
        EXECUTE format('ALTER TABLE %I.%I ATTACH PARTITION %I.%I FOR VALUES IN (%L)',
            app_schema, parent, tenant_schema, parent, tenant);
        IF parent IN ('node_runs', 'node_run_outputs') THEN
            EXECUTE format('ALTER TABLE %I.%I SET (autovacuum_vacuum_scale_factor = 0.05)',
                tenant_schema, parent);
        END IF;
    END LOOP;
END
$$;

DO $$
DECLARE
    app_schema name := current_schema();
    tenant record;
    old_schema name;
    new_schema name;
BEGIN
    FOR tenant IN SELECT id, slug FROM tenants ORDER BY slug
    LOOP
        old_schema := 'tenant_' ||
            CASE WHEN app_schema = 'public' THEN '' ELSE substr(md5(app_schema::text), 1, 16) || '_' END ||
            replace(tenant.id::text, '-', '');
        IF NOT EXISTS (
            SELECT 1 FROM pg_inherits
             WHERE inhparent = to_regclass(format('%I.flows', app_schema))
               AND inhrelid = to_regclass(format('%I.flows', old_schema))
        ) THEN
            RAISE EXCEPTION 'Expected tenant schema % with a flow partition for tenant %', old_schema, tenant.id;
        END IF;
        new_schema := rustmation_choose_tenant_schema(app_schema, tenant.id, tenant.slug);
        -- Renaming the namespace preserves relation OIDs, partition bounds and foreign keys.
        EXECUTE format('ALTER SCHEMA %I RENAME TO %I', old_schema, new_schema);
    END LOOP;
END
$$;
