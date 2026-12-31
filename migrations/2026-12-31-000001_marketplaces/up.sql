-- Each marketplace a repository or clone declares, as TJ last read it: the commit, its ETag and its
-- manifest, used when GitHub can't be reached. `repository` is `owner/name` in lowercase, and
-- `reference` the branch, tag or commit it is read at, or empty for the default branch. The one
-- row of the table it replaces isn't kept: the next launch reads the marketplace again.
DROP TABLE marketplace;
CREATE TABLE marketplaces(
    repository TEXT NOT NULL, reference TEXT NOT NULL,
    revision TEXT NOT NULL, etag TEXT, manifest TEXT NOT NULL,
    read_at TEXT NOT NULL,
    PRIMARY KEY(repository, reference)
) STRICT;
