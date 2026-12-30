-- The conversation that has the assignment of a handoff nobody has accepted yet. After an error its
-- client can go on with it, so a later turn there accepts the handoff.
ALTER TABLE transfers ADD COLUMN assigned_thread TEXT;
