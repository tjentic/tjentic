-- The conversations that have the assignment of a handoff they haven't accepted. After an error the
-- client can go on with it, so a later turn there accepts the handoff or, once another chat has it,
-- is refused.
CREATE TABLE transfer_assignments(
    host TEXT NOT NULL, native_id TEXT NOT NULL,
    transfer TEXT NOT NULL REFERENCES transfers(id),
    PRIMARY KEY(host, native_id)
) STRICT;
