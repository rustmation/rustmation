CREATE TABLE credentials (
    id             uuid PRIMARY KEY,
    tenant_id      uuid NOT NULL REFERENCES tenants (id) ON DELETE CASCADE,
    name           text NOT NULL CHECK (btrim(name) <> ''),
    type           text NOT NULL,
    sealed_fields  jsonb NOT NULL CHECK (jsonb_typeof(sealed_fields) = 'object'),
    key_id         text NOT NULL,
    public_meta    jsonb NOT NULL CHECK (jsonb_typeof(public_meta) = 'object'),
    created_by     uuid REFERENCES users (id) ON DELETE SET NULL,
    created_at     timestamptz NOT NULL DEFAULT now(),
    updated_at     timestamptz NOT NULL DEFAULT now(),
    UNIQUE (tenant_id, id)
);

ALTER TABLE flows ADD CONSTRAINT flows_tenant_id_unique UNIQUE (tenant_id, id);

CREATE TABLE flow_credentials (
    tenant_id      uuid NOT NULL,
    flow_id        uuid NOT NULL,
    credential_id  uuid NOT NULL,
    PRIMARY KEY (tenant_id, flow_id, credential_id),
    FOREIGN KEY (tenant_id, flow_id) REFERENCES flows (tenant_id, id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, credential_id) REFERENCES credentials (tenant_id, id)
);

CREATE INDEX flow_credentials_references_idx ON flow_credentials (tenant_id, credential_id);
