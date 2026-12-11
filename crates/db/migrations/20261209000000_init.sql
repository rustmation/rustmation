-- Tenants isolate all user data. Every tenant-owned table carries tenant_id.
CREATE TABLE tenants (
    id          uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    slug        text NOT NULL UNIQUE,
    name        text NOT NULL,
    created_at  timestamptz NOT NULL DEFAULT now()
);

-- Seeded so a fresh install is usable before OIDC/tenant management exists.
INSERT INTO tenants (id, slug, name)
VALUES ('00000000-0000-0000-0000-000000000001', 'default', 'Default');

CREATE TABLE flows (
    id          uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    tenant_id   uuid NOT NULL REFERENCES tenants (id) ON DELETE CASCADE,
    name        text NOT NULL,
    -- rustmation_engine::FlowDefinition as JSON
    definition  jsonb NOT NULL,
    enabled     boolean NOT NULL DEFAULT true,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX flows_tenant_idx ON flows (tenant_id);

CREATE TYPE run_status AS ENUM ('queued', 'running', 'succeeded', 'failed', 'cancelled');

-- A run is also the job-queue row: workers claim queued runs with
-- SELECT ... FOR UPDATE SKIP LOCKED.
CREATE TABLE runs (
    id            uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    tenant_id     uuid NOT NULL REFERENCES tenants (id) ON DELETE CASCADE,
    flow_id       uuid NOT NULL REFERENCES flows (id) ON DELETE CASCADE,
    status        run_status NOT NULL DEFAULT 'queued',
    trigger       text NOT NULL,           -- manual | cron | webhook | event
    input         jsonb NOT NULL DEFAULT '{}',
    error         text,
    attempts      integer NOT NULL DEFAULT 0,
    worker_id     text,
    heartbeat_at  timestamptz,
    run_after     timestamptz NOT NULL DEFAULT now(),
    created_at    timestamptz NOT NULL DEFAULT now(),
    started_at    timestamptz,
    finished_at   timestamptz
);
CREATE INDEX runs_queue_idx ON runs (run_after) WHERE status = 'queued';
CREATE INDEX runs_tenant_flow_idx ON runs (tenant_id, flow_id, created_at DESC);

-- One row per executed node; enables resume/retry after a worker crash.
CREATE TABLE node_runs (
    run_id       uuid NOT NULL REFERENCES runs (id) ON DELETE CASCADE,
    node_id      text NOT NULL,
    status       run_status NOT NULL,
    output       jsonb,
    branch       text,                    -- branch taken, see engine::Edge
    error        text,
    started_at   timestamptz NOT NULL DEFAULT now(),
    finished_at  timestamptz,
    PRIMARY KEY (run_id, node_id)
);

-- Wake idle workers when a run is enqueued (they also poll as a fallback).
CREATE FUNCTION notify_run_queued() RETURNS trigger AS $$
BEGIN
    PERFORM pg_notify('runs_queued', NEW.id::text);
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER runs_queued_notify
    AFTER INSERT ON runs
    FOR EACH ROW WHEN (NEW.status = 'queued')
    EXECUTE FUNCTION notify_run_queued();
