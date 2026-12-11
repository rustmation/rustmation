-- The first batch pins the target version. The checkpoint must outlive the child run.
ALTER TABLE subflow_calls ADD COLUMN flow_version bigint;

-- Normal batch resumptions advance the claim fence but do not spend the
-- worker-loss budget.
ALTER TABLE runs ADD COLUMN batch_reclaims integer NOT NULL DEFAULT 0;
