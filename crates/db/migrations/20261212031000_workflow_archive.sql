ALTER TABLE flows
    ADD COLUMN archive_id uuid,
    ADD COLUMN archived_at timestamptz,
    ADD CONSTRAINT flow_archive_state CHECK (
        (archive_id IS NULL AND archived_at IS NULL)
        OR (archive_id IS NOT NULL AND archived_at IS NOT NULL AND NOT enabled AND package_name IS NULL)
    );

CREATE INDEX flows_archive_page_idx ON flows (tenant_id, id) WHERE archive_id IS NOT NULL;
