CREATE TABLE worker_registrations (
    instance_id uuid PRIMARY KEY,
    worker_id text NOT NULL,
    version text NOT NULL,
    build_commit text,
    last_seen_at timestamptz NOT NULL,
    stopped boolean NOT NULL DEFAULT false
);
