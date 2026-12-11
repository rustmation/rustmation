CREATE TABLE git_sync_config (
    tenant_id uuid PRIMARY KEY REFERENCES tenants (id) ON DELETE CASCADE,
    repository_url text NOT NULL,
    branch text NOT NULL,
    credential_id uuid NOT NULL,
    environment text NOT NULL DEFAULT 'default',
    push_on_publish boolean NOT NULL DEFAULT false,
    baseline jsonb NOT NULL DEFAULT '{}'::jsonb
);

CREATE TABLE git_sync_jobs (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    tenant_id uuid NOT NULL REFERENCES git_sync_config (tenant_id) ON DELETE CASCADE,
    actor_id uuid REFERENCES users (id) ON DELETE SET NULL,
    direction text NOT NULL CHECK (direction IN ('pull','push')),
    status text NOT NULL DEFAULT 'queued' CHECK (status IN ('queued','running','succeeded','failed')),
    result text,
    lease uuid,
    lease_until timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    finished_at timestamptz
);
CREATE INDEX git_sync_jobs_tenant_idx ON git_sync_jobs (tenant_id, created_at DESC, id);
CREATE UNIQUE INDEX git_sync_queued_direction_idx ON git_sync_jobs (tenant_id, direction) WHERE status = 'queued';
