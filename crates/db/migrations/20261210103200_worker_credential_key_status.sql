-- NULL means the worker predates key reporting. An empty value means no key was loaded.
ALTER TABLE worker_registrations ADD COLUMN credential_key_id text;
