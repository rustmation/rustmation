CREATE TABLE plugin_versions (
    tenant_id uuid NOT NULL REFERENCES tenants (id) ON DELETE CASCADE,
    package text NOT NULL,
    version text NOT NULL,
    digest bytea NOT NULL CHECK (octet_length(digest) = 32),
    kinds text[] NOT NULL CHECK (cardinality(kinds) BETWEEN 1 AND 64),
    requested_hosts text[] NOT NULL,
    approved_hosts text[] NOT NULL DEFAULT '{}',
    requests_credential boolean NOT NULL DEFAULT false,
    allow_credential boolean NOT NULL DEFAULT false,
    enabled boolean NOT NULL DEFAULT false,
    component bytea NOT NULL CHECK (octet_length(component) BETWEEN 1 AND 25165824),
    installed_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (tenant_id, package, version),
    CHECK (approved_hosts <@ requested_hosts),
    CHECK (NOT allow_credential OR requests_credential)
);
