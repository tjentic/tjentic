-- Whether a copy holds what its plugin's symbolic links point to. Builds before this one left the
-- links out, so a copy they made is kept for the sessions that hold it and made again for the next.
ALTER TABLE copies ADD COLUMN linked INTEGER NOT NULL DEFAULT 0 CHECK(linked IN (0,1));
