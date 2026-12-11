-- New enum values must be committed before they can be used, so they live in
-- their own migration (each migration runs in its own transaction).
ALTER TYPE run_status ADD VALUE IF NOT EXISTS 'skipped';
ALTER TYPE run_status ADD VALUE IF NOT EXISTS 'waiting';
