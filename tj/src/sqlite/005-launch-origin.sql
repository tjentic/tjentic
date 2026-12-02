-- TJentic records every launch itself, so a launch no longer names the launcher that recorded it.
ALTER TABLE launches DROP COLUMN origin;
