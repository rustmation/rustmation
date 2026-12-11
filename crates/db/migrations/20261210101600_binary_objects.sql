CREATE TABLE binary_objects (
    tenant_id uuid NOT NULL REFERENCES tenants (id),
    id uuid NOT NULL,
    run_id uuid NOT NULL REFERENCES runs (id) ON DELETE CASCADE,
    size bigint NOT NULL CHECK (size BETWEEN 0 AND 67108864),
    PRIMARY KEY (tenant_id, id)
);

CREATE INDEX binary_objects_run_idx ON binary_objects (run_id);

CREATE TABLE binary_chunks (
    tenant_id uuid NOT NULL,
    object_id uuid NOT NULL,
    number integer NOT NULL CHECK (number >= 0),
    data bytea NOT NULL CHECK (octet_length(data) BETWEEN 1 AND 262144),
    PRIMARY KEY (tenant_id, object_id, number),
    FOREIGN KEY (tenant_id, object_id) REFERENCES binary_objects (tenant_id, id) ON DELETE CASCADE
);
