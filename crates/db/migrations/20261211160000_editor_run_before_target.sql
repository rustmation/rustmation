ALTER TABLE runs ADD COLUMN stop_before_target boolean NOT NULL DEFAULT false;
ALTER TABLE runs ADD CONSTRAINT runs_stop_before_target_check
    CHECK (NOT stop_before_target OR stop_node IS NOT NULL);
