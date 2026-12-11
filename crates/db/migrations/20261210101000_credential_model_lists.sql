ALTER TABLE credential_jobs DROP CONSTRAINT credential_jobs_kind_check;
ALTER TABLE credential_jobs ADD CONSTRAINT credential_jobs_kind_check
    CHECK (kind IN ('test', 'oauth_exchange', 'models'));
ALTER TABLE credential_jobs ADD COLUMN models text[] NOT NULL DEFAULT '{}';
