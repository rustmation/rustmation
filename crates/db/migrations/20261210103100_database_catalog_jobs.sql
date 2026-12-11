ALTER TABLE credential_jobs DROP CONSTRAINT credential_jobs_kind_check;
ALTER TABLE credential_jobs ADD CONSTRAINT credential_jobs_kind_check
    CHECK (kind IN ('test', 'oauth_exchange', 'models', 'database_catalog'));
ALTER TABLE credential_jobs
    ADD COLUMN database_catalog_request jsonb,
    ADD COLUMN database_catalog_page jsonb,
    ADD COLUMN credential_version timestamptz;
