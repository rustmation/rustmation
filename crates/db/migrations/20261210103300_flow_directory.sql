LOCK TABLE tenants IN SHARE ROW EXCLUSIVE MODE;

CREATE TABLE flow_folders (
    tenant_id uuid NOT NULL REFERENCES tenants (id) ON DELETE CASCADE,
    id uuid NOT NULL DEFAULT gen_random_uuid(),
    parent_id uuid,
    name text NOT NULL CHECK (name <> ''),
    PRIMARY KEY (tenant_id, id),
    UNIQUE NULLS NOT DISTINCT (tenant_id, parent_id, name)
) PARTITION BY LIST (tenant_id);

CREATE TABLE flow_activity (
    tenant_id uuid NOT NULL,
    flow_id uuid NOT NULL,
    last_start timestamptz NOT NULL,
    last_production_start timestamptz,
    PRIMARY KEY (tenant_id, flow_id)
) PARTITION BY LIST (tenant_id);

-- New tenants discover both parents through rustmation_create_tenant_schema.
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
        FOREACH parent IN ARRAY ARRAY['flow_folders', 'flow_activity']::name[]
        LOOP
            EXECUTE format('CREATE TABLE %I.%I PARTITION OF %I.%I %s',
                partition.tenant_schema, parent, app_schema, parent, partition.bounds);
        END LOOP;
    END LOOP;
END
$$;

ALTER TABLE flow_folders ADD FOREIGN KEY (tenant_id, parent_id) REFERENCES flow_folders (tenant_id, id);
ALTER TABLE flow_activity ADD FOREIGN KEY (tenant_id, flow_id) REFERENCES flows (tenant_id, id) ON DELETE CASCADE;
ALTER TABLE flows ADD COLUMN folder_id uuid,
    ADD COLUMN activity_since timestamptz NOT NULL DEFAULT now(),
    ADD FOREIGN KEY (tenant_id, folder_id) REFERENCES flow_folders (tenant_id, id);
CREATE INDEX flows_folder_idx ON flows (tenant_id, folder_id) WHERE folder_id IS NOT NULL;

INSERT INTO flow_folders (tenant_id, name)
SELECT DISTINCT tenant_id, btrim(settings->>'folder')
FROM flows WHERE btrim(settings->>'folder') <> '';

UPDATE flows f SET folder_id = d.id, settings = f.settings - 'folder'
FROM flow_folders d WHERE d.tenant_id = f.tenant_id AND d.name = btrim(f.settings->>'folder');

CREATE FUNCTION rustmation_folder_tree(p_tenant uuid)
RETURNS TABLE (id uuid, parent_id uuid, name text, path text[], ancestors uuid[])
LANGUAGE sql STABLE SET search_path FROM CURRENT AS $$
    WITH RECURSIVE tree AS (
        SELECT f.id, f.parent_id, f.name, ARRAY[f.name] AS path, ARRAY[f.id] AS ancestors
        FROM flow_folders f WHERE f.tenant_id = p_tenant AND f.parent_id IS NULL
        UNION ALL
        SELECT f.id, f.parent_id, f.name, t.path || f.name, t.ancestors || f.id
        FROM tree t JOIN flow_folders f ON f.tenant_id = p_tenant AND f.parent_id = t.id
    )
    SELECT * FROM tree
$$;

CREATE FUNCTION rustmation_flow_call_targets(definition jsonb)
RETURNS TABLE (target text, call_sites bigint)
LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
    SELECT CASE WHEN pg_input_is_valid(node->'config'->>'flowId', 'uuid')
                THEN ((node->'config'->>'flowId')::uuid)::text
                ELSE node->'config'->>'flowId' END, count(*)
    FROM jsonb_array_elements(definition->'nodes') AS nodes(node)
    WHERE node->>'type' = 'core.executeFlow' AND node->'disabled' IS DISTINCT FROM 'true'::jsonb
      AND nullif(btrim(node->'config'->>'flowId'), '') IS NOT NULL
    GROUP BY 1
$$;

CREATE INDEX runs_flow_last_start_idx ON runs (tenant_id, flow_id, started_at DESC)
    WHERE started_at IS NOT NULL;
CREATE INDEX runs_flow_last_production_start_idx ON runs (tenant_id, flow_id, started_at DESC)
    WHERE started_at IS NOT NULL AND mode = 'trigger';
CREATE INDEX runs_flow_in_flight_idx ON runs (tenant_id, flow_id, mode)
    WHERE status IN ('queued', 'running', 'waiting');

-- Retention and manual deletion share this path. A flow's cascade has no
-- surviving owner, so deleting the workflow also deletes its activity summary.
CREATE FUNCTION rustmation_keep_flow_activity() RETURNS trigger
LANGUAGE plpgsql SET search_path FROM CURRENT AS $$
BEGIN
    INSERT INTO flow_activity AS a (tenant_id, flow_id, last_start, last_production_start)
    SELECT r.tenant_id, r.flow_id, max(r.started_at),
           max(r.started_at) FILTER (WHERE r.mode = 'trigger')
    FROM removed_runs r JOIN flows f ON f.tenant_id = r.tenant_id AND f.id = r.flow_id
    WHERE r.started_at IS NOT NULL
    GROUP BY r.tenant_id, r.flow_id ORDER BY r.tenant_id, r.flow_id
    ON CONFLICT (tenant_id, flow_id) DO UPDATE
        SET last_start = greatest(a.last_start, excluded.last_start),
            last_production_start = greatest(a.last_production_start, excluded.last_production_start)
    WHERE excluded.last_start > a.last_start
       OR excluded.last_production_start > a.last_production_start
       OR (a.last_production_start IS NULL AND excluded.last_production_start IS NOT NULL);
    RETURN NULL;
END
$$;

CREATE TRIGGER runs_keep_flow_activity AFTER DELETE ON runs
    REFERENCING OLD TABLE AS removed_runs FOR EACH STATEMENT
    EXECUTE FUNCTION rustmation_keep_flow_activity();
