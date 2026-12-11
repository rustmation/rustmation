CREATE TABLE flow_versions (
    tenant_id uuid NOT NULL,
    flow_id uuid NOT NULL,
    version bigint NOT NULL CHECK (version > 0),
    name text NOT NULL,
    definition jsonb NOT NULL,
    settings jsonb NOT NULL,
    author_id uuid REFERENCES users (id) ON DELETE SET NULL,
    message text NOT NULL DEFAULT '',
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (tenant_id, flow_id, version),
    FOREIGN KEY (tenant_id, flow_id) REFERENCES flows (tenant_id, id) ON DELETE CASCADE
);

INSERT INTO flow_versions (tenant_id, flow_id, version, name, definition, settings, message, created_at)
SELECT tenant_id, id, 1, name, definition, settings, 'Version before upgrade', updated_at FROM flows;

ALTER TABLE flows ADD COLUMN draft_version bigint NOT NULL DEFAULT 1;
ALTER TABLE flows ADD COLUMN published_version bigint;
ALTER TABLE flows ADD COLUMN portable_id uuid;
UPDATE flows SET portable_id = id;
ALTER TABLE flows ALTER COLUMN portable_id SET DEFAULT gen_random_uuid();
ALTER TABLE flows ALTER COLUMN portable_id SET NOT NULL;
ALTER TABLE flows ADD UNIQUE (tenant_id, portable_id);
-- Preserve the effective graph of existing workflows, including inactive subflows.
UPDATE flows SET published_version = 1;
ALTER TABLE flows ADD CONSTRAINT flows_draft_version_fk
    FOREIGN KEY (tenant_id, id, draft_version) REFERENCES flow_versions (tenant_id, flow_id, version)
    DEFERRABLE INITIALLY DEFERRED;
ALTER TABLE flows ADD CONSTRAINT flows_published_version_fk
    FOREIGN KEY (tenant_id, id, published_version) REFERENCES flow_versions (tenant_id, flow_id, version)
    DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE flow_credentials ADD COLUMN draft boolean NOT NULL DEFAULT true;
ALTER TABLE flow_credentials ADD COLUMN published boolean NOT NULL DEFAULT false;
UPDATE flow_credentials SET published = true;

ALTER TABLE runs ADD COLUMN flow_version bigint;
ALTER TABLE runs ADD COLUMN variables jsonb NOT NULL DEFAULT '{}'::jsonb;
ALTER TABLE runs ADD CONSTRAINT runs_flow_version_fk
    FOREIGN KEY (tenant_id, flow_id, flow_version) REFERENCES flow_versions (tenant_id, flow_id, version)
    DEFERRABLE INITIALLY DEFERRED;

CREATE TABLE environment_variables (
    tenant_id uuid NOT NULL REFERENCES tenants (id) ON DELETE CASCADE,
    environment text NOT NULL,
    name text NOT NULL,
    value jsonb NOT NULL,
    PRIMARY KEY (tenant_id, environment, name)
);

CREATE FUNCTION rustmation_variables(p_tenant uuid, p_settings jsonb) RETURNS jsonb
LANGUAGE sql STABLE AS $$
    SELECT coalesce(jsonb_object_agg(name, value), '{}'::jsonb)
    FROM environment_variables
    WHERE tenant_id = p_tenant AND environment = coalesce(p_settings->>'environment', 'default')
$$;

CREATE OR REPLACE FUNCTION dispatch_next_run() RETURNS uuid LANGUAGE plpgsql VOLATILE AS $$
DECLARE
    candidate uuid;
    tenant_limit integer;
    selected_run uuid;
BEGIN
    FOR candidate IN
        SELECT t.id FROM tenants t
        WHERE EXISTS (SELECT 1 FROM dispatchable_runs r WHERE r.tenant_id = t.id)
        ORDER BY t.last_dispatched_at NULLS FIRST, t.id
    LOOP
        PERFORM 1 FROM tenants t WHERE t.id = candidate FOR NO KEY UPDATE SKIP LOCKED;
        IF NOT FOUND THEN
            CONTINUE;
        END IF;
        SELECT max_concurrent_runs INTO tenant_limit FROM tenant_settings WHERE tenant_id = candidate;
        IF tenant_limit IS NOT NULL AND (
            SELECT count(*) FROM runs WHERE tenant_id = candidate AND status = 'running'
        ) >= tenant_limit THEN
            CONTINUE;
        END IF;
        SELECT r.id INTO selected_run
        FROM dispatchable_runs r
        JOIN flows f ON f.tenant_id = r.tenant_id AND f.id = r.flow_id
        LEFT JOIN flow_versions p ON p.tenant_id = f.tenant_id AND p.flow_id = f.id AND p.version = f.published_version
        CROSS JOIN LATERAL (SELECT coalesce(p.settings, f.settings)->>'max_concurrent_runs' AS cap) flow
        WHERE r.tenant_id = candidate AND (
            flow.cap IS NULL OR (
                SELECT count(*) FROM runs active
                WHERE active.tenant_id = r.tenant_id AND active.flow_id = r.flow_id AND active.status = 'running'
            ) < flow.cap::integer
        )
        ORDER BY r.priority, r.run_after, r.id
        FOR UPDATE OF r SKIP LOCKED LIMIT 1;
        IF FOUND THEN
            UPDATE tenants SET last_dispatched_at = clock_timestamp() WHERE id = candidate;
            RETURN selected_run;
        END IF;
    END LOOP;
    RETURN NULL;
END;
$$;
