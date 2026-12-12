LOCK TABLE tenants IN SHARE ROW EXCLUSIVE MODE;

CREATE TABLE flow_packages (
    tenant_id uuid NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    name text NOT NULL,
    draft jsonb NOT NULL,
    revision bigint NOT NULL DEFAULT 1,
    PRIMARY KEY (tenant_id, name)
) PARTITION BY LIST (tenant_id);

CREATE TABLE flow_package_releases (
    tenant_id uuid NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    name text NOT NULL,
    version text NOT NULL,
    digest text NOT NULL,
    major bigint NOT NULL,
    minor bigint NOT NULL,
    patch bigint NOT NULL,
    summary jsonb NOT NULL,
    artifact text NOT NULL,
    environment text NOT NULL,
    variables text[] NOT NULL,
    deprecated boolean NOT NULL DEFAULT false,
    is_test boolean NOT NULL DEFAULT false,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (tenant_id, id),
    UNIQUE (tenant_id, name, version)
) PARTITION BY LIST (tenant_id);
CREATE INDEX flow_package_release_versions ON flow_package_releases
    (tenant_id, name, major DESC, minor DESC, patch DESC) WHERE NOT is_test;
CREATE INDEX flow_package_test_age ON flow_package_releases (created_at) WHERE is_test;

-- Indexed public targets are stored separately from member graphs and folder data.
CREATE TABLE flow_package_entries (
    tenant_id uuid NOT NULL,
    release_id uuid NOT NULL,
    key text NOT NULL,
    member uuid NOT NULL,
    trigger_node text NOT NULL,
    result_node text NOT NULL,
    result_port text NOT NULL,
    output_schema jsonb NOT NULL,
    PRIMARY KEY (tenant_id, release_id, key),
    FOREIGN KEY (tenant_id, release_id) REFERENCES flow_package_releases (tenant_id, id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, member) REFERENCES flows (tenant_id, id)
) PARTITION BY LIST (tenant_id);

DO $$
DECLARE
    app_schema name := current_schema();
    partition record;
    parent name;
BEGIN
    FOR partition IN
        SELECT n.nspname AS tenant_schema, pg_get_expr(c.relpartbound, c.oid) AS bounds
        FROM pg_inherits i
        JOIN pg_class c ON c.oid = i.inhrelid
        JOIN pg_namespace n ON n.oid = c.relnamespace
        WHERE i.inhparent = format('%I.flows', app_schema)::regclass
    LOOP
        FOREACH parent IN ARRAY ARRAY['flow_packages', 'flow_package_releases', 'flow_package_entries']::name[] LOOP
            EXECUTE format('CREATE TABLE %I.%I PARTITION OF %I.%I %s',
                partition.tenant_schema, parent, app_schema, parent, partition.bounds);
        END LOOP;
    END LOOP;
END
$$;

ALTER TABLE flows
    ADD COLUMN package_name text,
    ADD COLUMN package_release_id uuid,
    ADD COLUMN package_member_key uuid,
    ADD FOREIGN KEY (tenant_id, package_release_id) REFERENCES flow_package_releases (tenant_id, id),
    ADD CHECK ((package_name IS NULL) = (package_member_key IS NULL)),
    ADD CHECK (package_release_id IS NULL OR package_name IS NOT NULL),
    ADD CHECK (package_name IS NULL OR (NOT enabled AND published_version IS NULL AND folder_id IS NULL));
CREATE INDEX flows_package_members ON flows (tenant_id, package_name, package_release_id, id)
    WHERE package_name IS NOT NULL;
CREATE UNIQUE INDEX flows_package_draft_key ON flows (tenant_id, package_name, package_member_key)
    WHERE package_name IS NOT NULL AND package_release_id IS NULL;
CREATE UNIQUE INDEX flows_package_release_key ON flows (tenant_id, package_release_id, package_member_key)
    WHERE package_release_id IS NOT NULL;

ALTER TABLE subflow_calls
    ADD COLUMN result_node text,
    ADD COLUMN result_port text,
    ADD COLUMN package_release_id uuid;
ALTER TABLE runs ADD COLUMN package_test_entry text;

CREATE FUNCTION rustmation_package_variables(p_tenant uuid, p_release uuid, p_settings jsonb) RETURNS jsonb
LANGUAGE sql STABLE SET search_path FROM CURRENT AS $$
    SELECT CASE WHEN p_release IS NULL THEN rustmation_variables(p_tenant, p_settings)
        ELSE (
            SELECT coalesce(jsonb_object_agg(v.key, v.value), '{}'::jsonb)
            FROM flow_package_releases r
            CROSS JOIN LATERAL jsonb_each(rustmation_variables(p_tenant, jsonb_build_object('environment', r.environment))) v
            WHERE r.tenant_id = p_tenant AND r.id = p_release AND v.key = ANY(r.variables)
        ) END
$$;

CREATE OR REPLACE FUNCTION collect_subflow_result() RETURNS trigger AS $$
DECLARE
    result jsonb;
    bytes integer;
    selected_node text;
    selected_port text;
BEGIN
    IF NEW.awaited_by_parent THEN
        SELECT result_node, result_port INTO selected_node, selected_port
          FROM subflow_calls WHERE child_run_id = NEW.id AND tenant_id = NEW.tenant_id AND wait;
        IF FOUND AND NEW.status = 'succeeded' THEN
            IF selected_node IS NOT NULL THEN
                SELECT items, size_bytes INTO result, bytes FROM node_run_outputs
                  WHERE tenant_id = NEW.tenant_id AND run_id = NEW.id
                    AND node_id = selected_node AND port = selected_port;
            ELSE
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
