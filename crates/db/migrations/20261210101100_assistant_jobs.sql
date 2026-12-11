CREATE TABLE assistant_settings (
    tenant_id uuid PRIMARY KEY REFERENCES tenants (id) ON DELETE CASCADE,
    credential_id uuid,
    model text NOT NULL DEFAULT '',
    include_run_data boolean NOT NULL DEFAULT false,
    FOREIGN KEY (tenant_id, credential_id) REFERENCES credentials (tenant_id, id)
        ON DELETE SET NULL (credential_id)
);

CREATE TABLE assistant_jobs (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    tenant_id uuid NOT NULL REFERENCES tenants (id) ON DELETE CASCADE,
    user_id uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    flow_id uuid NOT NULL REFERENCES flows (id) ON DELETE CASCADE,
    credential_id uuid NOT NULL,
    model text NOT NULL,
    draft_hash bytea NOT NULL,
    allow_patch boolean NOT NULL,
    prompt text NOT NULL,
    status text NOT NULL DEFAULT 'queued' CHECK (status IN ('queued', 'running', 'succeeded', 'failed')),
    result jsonb,
    error text,
    attempts integer NOT NULL DEFAULT 0,
    created_at timestamptz NOT NULL DEFAULT now(),
    started_at timestamptz,
    finished_at timestamptz,
    FOREIGN KEY (tenant_id, credential_id) REFERENCES credentials (tenant_id, id) ON DELETE CASCADE
);

CREATE INDEX assistant_jobs_ready_idx ON assistant_jobs (created_at)
    WHERE status IN ('queued', 'running');
CREATE INDEX assistant_jobs_tenant_idx ON assistant_jobs (tenant_id, user_id, id);
