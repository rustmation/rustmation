ALTER TABLE trigger_registrations
    ADD COLUMN poll_last_attempt_at TIMESTAMPTZ,
    ADD COLUMN poll_last_success_at TIMESTAMPTZ,
    ADD COLUMN poll_lease_until TIMESTAMPTZ,
    ADD COLUMN poll_outcome TEXT CHECK (
        poll_outcome IN ('no_runs', 'runs_enqueued', 'source_error', 'timed_out')
    );
