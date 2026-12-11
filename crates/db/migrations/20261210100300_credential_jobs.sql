CREATE TABLE credential_jobs (
    id             uuid PRIMARY KEY,
    tenant_id      uuid NOT NULL,
    credential_id  uuid NOT NULL,
    kind           text NOT NULL CHECK (kind IN ('test', 'oauth_exchange')),
    status         text NOT NULL CHECK (status IN ('awaiting_callback', 'queued', 'running', 'succeeded', 'failed')),
    attempts       integer NOT NULL DEFAULT 0,
    state_hash     bytea UNIQUE,
    expires_at     timestamptz NOT NULL DEFAULT (now() + interval '10 minutes'),
    redirect_uri   text,
    sealed_payload jsonb NOT NULL DEFAULT '{}',
    error          text,
    created_at     timestamptz NOT NULL DEFAULT now(),
    started_at     timestamptz,
    finished_at    timestamptz,
    FOREIGN KEY (tenant_id, credential_id) REFERENCES credentials (tenant_id, id) ON DELETE CASCADE
);

CREATE INDEX credential_jobs_queue_idx ON credential_jobs (created_at)
    WHERE status IN ('queued', 'running');
CREATE INDEX credential_jobs_history_idx ON credential_jobs (tenant_id, expires_at);
