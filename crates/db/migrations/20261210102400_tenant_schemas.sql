-- Keep the shared queue and its run IDs. Derive the new partition key of
-- execution details from the owning run, including for previously queued runs.
ALTER TABLE runs ADD UNIQUE (tenant_id, id);
ALTER TABLE node_runs ADD COLUMN tenant_id uuid;
ALTER TABLE node_run_outputs ADD COLUMN tenant_id uuid;
ALTER TABLE node_runs DISABLE TRIGGER node_runs_event_notify;
UPDATE node_runs n SET tenant_id = r.tenant_id FROM runs r WHERE n.run_id = r.id;
UPDATE node_run_outputs o SET tenant_id = r.tenant_id FROM runs r WHERE o.run_id = r.id;
ALTER TABLE node_runs ALTER COLUMN tenant_id SET NOT NULL;
ALTER TABLE node_run_outputs ALTER COLUMN tenant_id SET NOT NULL;

CREATE TEMP TABLE tenant_partition_parents (name name PRIMARY KEY) ON COMMIT DROP;
INSERT INTO tenant_partition_parents VALUES
    ('agent_steps'), ('ai_memory'), ('ai_usage_monthly'), ('ai_vectors'),
    ('assistant_settings'), ('audit_events'), ('binary_chunks'), ('binary_objects'),
    ('credentials'), ('environment_variables'), ('flow_credentials'), ('flow_versions'),
    ('flows'), ('git_sync_config'), ('node_run_outputs'), ('node_runs'),
    ('plugin_versions'), ('subflow_calls'), ('tenant_settings'), ('trigger_deliveries'),
    ('webhook_request_windows');

-- Save the constraints on or pointing to a table that will be replaced. The
-- few old run/flow references that used a global ID now check both keys.
CREATE TEMP TABLE tenant_partition_foreign_keys ON COMMIT DROP AS
SELECT n.nspname AS schema_name, t.relname AS table_name, c.conname AS constraint_name,
       CASE
           WHEN t.relname IN ('runs', 'assistant_jobs', 'ai_memory')
                AND c.conname = t.relname || '_flow_id_fkey' THEN
               'FOREIGN KEY (tenant_id, flow_id) REFERENCES flows (tenant_id, id) ON DELETE CASCADE'
           WHEN t.relname IN ('node_runs', 'agent_steps', 'binary_objects')
                AND c.conname = t.relname || '_run_id_fkey' THEN
               'FOREIGN KEY (tenant_id, run_id) REFERENCES runs (tenant_id, id) ON DELETE CASCADE'
           WHEN t.relname = 'node_run_outputs' AND c.conname = 'node_run_outputs_run_id_node_id_fkey' THEN
               'FOREIGN KEY (tenant_id, run_id, node_id) REFERENCES node_runs (tenant_id, run_id, node_id) ON DELETE CASCADE'
           WHEN t.relname = 'subflow_calls' AND c.conname = 'subflow_calls_parent_run_id_fkey' THEN
               'FOREIGN KEY (tenant_id, parent_run_id) REFERENCES runs (tenant_id, id) ON DELETE CASCADE'
           ELSE pg_get_constraintdef(c.oid)
       END AS definition
FROM pg_constraint c
JOIN pg_class t ON t.oid = c.conrelid
JOIN pg_namespace n ON n.oid = t.relnamespace
WHERE c.contype = 'f' AND c.conparentid = 0 AND (
    c.conrelid IN (SELECT to_regclass(format('%I.%I', current_schema(), name)) FROM tenant_partition_parents)
    OR c.confrelid IN (SELECT to_regclass(format('%I.%I', current_schema(), name)) FROM tenant_partition_parents)
);

DO $$
DECLARE
    fk record;
BEGIN
    FOR fk IN SELECT * FROM tenant_partition_foreign_keys ORDER BY schema_name, table_name, constraint_name
    LOOP
        EXECUTE format('ALTER TABLE %I.%I DROP CONSTRAINT %I', fk.schema_name, fk.table_name, fk.constraint_name);
    END LOOP;
END
$$;

-- PostgreSQL requires each parent uniqueness constraint to include the
-- partition key. Other indexes, defaults, and checks are copied as-is.
ALTER TABLE flows DROP CONSTRAINT flows_tenant_id_unique,
    DROP CONSTRAINT flows_pkey, ADD PRIMARY KEY (tenant_id, id);
ALTER TABLE credentials DROP CONSTRAINT credentials_tenant_id_id_key,
    DROP CONSTRAINT credentials_pkey, ADD PRIMARY KEY (tenant_id, id);
ALTER TABLE node_runs DROP CONSTRAINT node_runs_pkey, ADD PRIMARY KEY (tenant_id, run_id, node_id);
ALTER TABLE node_run_outputs DROP CONSTRAINT node_run_outputs_pkey,
    ADD PRIMARY KEY (tenant_id, run_id, node_id, port);
ALTER TABLE agent_steps DROP CONSTRAINT agent_steps_pkey,
    ADD PRIMARY KEY (tenant_id, run_id, node_id, attempt, item_index, ordinal);
ALTER TABLE ai_memory DROP CONSTRAINT ai_memory_pkey, ADD PRIMARY KEY (tenant_id, id),
    DROP CONSTRAINT ai_memory_run_id_node_id_item_index_key, ADD UNIQUE (tenant_id, run_id, node_id, item_index);
ALTER TABLE audit_events DROP CONSTRAINT audit_events_pkey, ADD PRIMARY KEY (tenant_id, id);
ALTER TABLE subflow_calls DROP CONSTRAINT subflow_calls_pkey,
    ADD PRIMARY KEY (tenant_id, parent_run_id, node_id, attempt, ordinal),
    DROP CONSTRAINT subflow_calls_child_run_id_key, ADD UNIQUE (tenant_id, child_run_id);

-- Discover the tenant-partitioned parents so future migrations can add a
-- partitioned table without replacing this function. Attach an empty table
-- instead of taking an ACCESS EXCLUSIVE lock on the live parent.
CREATE FUNCTION rustmation_create_tenant_schema(app_schema name, tenant uuid) RETURNS void
LANGUAGE plpgsql SET search_path = pg_catalog AS $$
DECLARE
    tenant_schema name := 'tenant_' ||
        CASE WHEN app_schema = 'public' THEN '' ELSE substr(md5(app_schema::text), 1, 16) || '_' END ||
        replace(tenant::text, '-', '');
    parent name;
BEGIN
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

CREATE FUNCTION rustmation_provision_tenant() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog AS $$
BEGIN
    EXECUTE format('SELECT %I.rustmation_create_tenant_schema($1, $2)', TG_TABLE_SCHEMA)
        USING TG_TABLE_SCHEMA::name, NEW.id;
    RETURN NEW;
END
$$;

DO $$
DECLARE
    app_schema name := current_schema();
    staging_schema name := 'rustmation_tenant_migration_' || substr(md5(app_schema::text), 1, 16);
    parent name;
    tenant uuid;
    columns text;
    fk record;
    memory_last bigint;
    memory_called boolean;
BEGIN
    EXECUTE format('CREATE SCHEMA %I', staging_schema);
    FOR parent IN SELECT name FROM tenant_partition_parents ORDER BY name
    LOOP
        EXECUTE format('ALTER TABLE %I.%I SET SCHEMA %I', app_schema, parent, staging_schema);
        EXECUTE format('CREATE TABLE %I.%I (LIKE %I.%I INCLUDING ALL) PARTITION BY LIST (tenant_id)',
            app_schema, parent, staging_schema, parent);
    END LOOP;

    FOR tenant IN SELECT id FROM tenants ORDER BY id
    LOOP
        PERFORM rustmation_create_tenant_schema(app_schema, tenant);
    END LOOP;

    FOR parent IN SELECT name FROM tenant_partition_parents ORDER BY name
    LOOP
        SELECT string_agg(quote_ident(attname), ', ' ORDER BY attnum) INTO columns
        FROM pg_attribute WHERE attrelid = to_regclass(format('%I.%I', app_schema, parent))
            AND attnum > 0 AND NOT attisdropped AND attgenerated = '';
        EXECUTE format('INSERT INTO %I.%I (%s) OVERRIDING SYSTEM VALUE SELECT %s FROM %I.%I',
            app_schema, parent, columns, columns, staging_schema, parent);
    END LOOP;

    EXECUTE format('SELECT last_value, is_called FROM %s',
        pg_get_serial_sequence(format('%I.ai_memory', staging_schema), 'id'))
        INTO memory_last, memory_called;
    PERFORM setval(pg_get_serial_sequence(format('%I.ai_memory', app_schema), 'id'), memory_last, memory_called);

    FOR fk IN SELECT * FROM tenant_partition_foreign_keys ORDER BY schema_name, table_name, constraint_name
    LOOP
        EXECUTE format('ALTER TABLE %I.%I ADD CONSTRAINT %I %s',
            fk.schema_name, fk.table_name, fk.constraint_name, fk.definition);
    END LOOP;

    -- Views bind to the table OID. Point the scheduler's view at the new
    -- subflow_calls parent before dropping the old tables.
    CREATE OR REPLACE VIEW dispatchable_runs AS
    SELECT r.id, r.tenant_id, r.flow_id, r.priority, r.run_after
    FROM runs r
    WHERE r.status IN ('queued', 'waiting') AND (
        r.run_after <= now()
        OR (r.awaiting_node IS NOT NULL AND NOT EXISTS (
            SELECT 1 FROM subflow_calls c WHERE c.parent_run_id = r.id
              AND c.tenant_id = r.tenant_id AND c.node_id = r.awaiting_node
              AND c.attempt = r.awaiting_attempt AND c.status IS NULL
        ))
    );

    -- RESTRICT is intentional: an unexpected dependency aborts the migration.
    EXECUTE 'DROP TABLE ' || (
        SELECT string_agg(format('%I.%I', staging_schema, name), ', ') FROM tenant_partition_parents
    );
    EXECUTE format('DROP SCHEMA %I', staging_schema);
END
$$;

CREATE TRIGGER tenants_provision_schema AFTER INSERT ON tenants
    FOR EACH ROW EXECUTE FUNCTION rustmation_provision_tenant();

CREATE TRIGGER node_runs_event_notify AFTER INSERT OR UPDATE ON node_runs
    FOR EACH ROW EXECUTE FUNCTION notify_run_event();

-- Legacy webhook URLs contain only the flow UUID, so keep a small global
-- lookup (and preserve UUID uniqueness across all flow partitions).
CREATE TABLE flow_routes (
    flow_id uuid PRIMARY KEY,
    tenant_id uuid NOT NULL,
    FOREIGN KEY (tenant_id, flow_id) REFERENCES flows (tenant_id, id)
        ON UPDATE CASCADE ON DELETE CASCADE
);
INSERT INTO flow_routes SELECT id, tenant_id FROM flows;

CREATE FUNCTION rustmation_register_flow_route() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog AS $$
BEGIN
    EXECUTE format('INSERT INTO %I.flow_routes (flow_id, tenant_id) VALUES ($1, $2)', TG_ARGV[0])
        USING NEW.id, NEW.tenant_id;
    RETURN NEW;
END
$$;

DO $$
BEGIN
    EXECUTE format('CREATE TRIGGER flows_register_route AFTER INSERT ON %I.flows
        FOR EACH ROW EXECUTE FUNCTION %I.rustmation_register_flow_route(%L)',
        current_schema(), current_schema(), current_schema());
END
$$;

CREATE OR REPLACE FUNCTION apply_execution_data_policy() RETURNS trigger AS $$
BEGIN
    IF NEW.data_policy = 'none' OR (NEW.data_policy = 'on_error' AND NEW.status = 'succeeded') THEN
        DELETE FROM node_run_outputs WHERE tenant_id = NEW.tenant_id AND run_id = NEW.id;
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE FUNCTION collect_subflow_result() RETURNS trigger AS $$
DECLARE
    result jsonb;
    bytes integer;
BEGIN
    IF NEW.awaited_by_parent AND EXISTS (
        SELECT 1 FROM subflow_calls WHERE child_run_id = NEW.id AND tenant_id = NEW.tenant_id AND wait
    ) THEN
        IF NEW.status = 'succeeded' THEN
            SELECT o.items, o.size_bytes INTO result, bytes
              FROM node_runs n
              LEFT JOIN LATERAL (
                  SELECT items, size_bytes FROM node_run_outputs
                   WHERE tenant_id = NEW.tenant_id AND run_id = n.run_id AND node_id = n.node_id
                   ORDER BY (port = 'main') DESC, port LIMIT 1
              ) o ON true
             WHERE n.tenant_id = NEW.tenant_id AND n.run_id = NEW.id
               AND (n.status = 'succeeded' OR (n.status = 'skipped' AND o.items IS NOT NULL))
             ORDER BY n.finished_at DESC, n.node_id DESC LIMIT 1;
        END IF;
    END IF;
    IF NEW.parent_run_id IS NOT NULL THEN
        UPDATE subflow_calls SET status = NEW.status, error = NEW.error,
            output = CASE WHEN wait THEN result END,
            output_bytes = CASE WHEN wait THEN coalesce(bytes, 0) ELSE 0 END
          WHERE child_run_id = NEW.id AND tenant_id = NEW.tenant_id;
        IF NEW.awaited_by_parent THEN
            PERFORM pg_notify('runs_queued', NEW.parent_run_id::text);
        END IF;
    END IF;
    IF NEW.has_subflows THEN
        UPDATE subflow_calls SET wait = false, output = NULL, output_bytes = 0
         WHERE parent_run_id = NEW.id AND tenant_id = NEW.tenant_id AND wait;
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;
