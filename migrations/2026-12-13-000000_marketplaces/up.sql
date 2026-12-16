-- Each marketplace TJ reads: its GitHub repository (`owner/name`) and the branch, tag or commit its
-- settings name there, `HEAD` for the default branch; the name its plugins' identities end in; and
-- the commit TJ last read, its ETag and its manifest, used when GitHub can't be reached.
--
-- It replaces the one-row table, whose read is dropped: the next launch reads the marketplace
-- again. It is a migration of its own, not a new baseline, because a new baseline resets every
-- table, and only this record may be reset (Tommy, 13 Dec 2026).
DROP TABLE marketplace;
CREATE TABLE marketplaces(
    repository TEXT NOT NULL, reference TEXT NOT NULL,
    name TEXT NOT NULL,
    revision TEXT NOT NULL, etag TEXT, manifest TEXT NOT NULL,
    read_at TEXT NOT NULL,
    PRIMARY KEY(repository, reference)
) STRICT;
