-- Each marketplace TJ reads, by its GitHub repository (`owner/name`): its default-branch commit TJ
-- last read, its ETag and its manifest, used when GitHub can't be reached. It replaces the one-row
-- table, whose read is dropped: the next launch reads the marketplace again.
DROP TABLE marketplace;
CREATE TABLE marketplaces(
    repository TEXT NOT NULL PRIMARY KEY,
    revision TEXT NOT NULL, etag TEXT, manifest TEXT NOT NULL,
    read_at TEXT NOT NULL
) STRICT;
