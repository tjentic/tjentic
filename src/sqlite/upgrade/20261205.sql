-- Turns the store of the builds from 5 to 23 Dec 2026 into the one the 20 Dec baseline builds.
-- Only requests to create a tracker item differ. The old ones lack the type, priority and other
-- fields a request now needs, so they stay in the store this copy was made from. The table is
-- spelled as the baseline spells it, since the two schemas are compared as text.
DROP TABLE item_requests;
CREATE TABLE item_requests(
    id TEXT PRIMARY KEY,
    provider TEXT NOT NULL, scope TEXT NOT NULL, destination TEXT NOT NULL,
    -- The work item: every field TJ requires, as TJ names them.
    title TEXT NOT NULL,
    kind TEXT NOT NULL CHECK(kind IN ('Bug','Task','Feature')),
    priority TEXT NOT NULL CHECK(priority IN ('P1','P2','P3')),
    -- JSON arrays of part names: at least one affected, and any needed.
    affects TEXT NOT NULL, broken INTEGER NOT NULL CHECK(broken IN (0,1)), needs TEXT NOT NULL,
    problem TEXT NOT NULL,
    -- A JSON array of lines, at least one.
    done_when TEXT NOT NULL,
    design TEXT, details TEXT,
    -- A JSON object of the destination's declared field names and their values.
    fields TEXT NOT NULL,
    parent INTEGER REFERENCES tracker_references(id),
    requested_at TEXT NOT NULL,
    state TEXT NOT NULL CHECK(state IN ('requested','attempted','created','complete')),
    -- When the attempt whose outcome is unknown started.
    attempted_at TEXT,
    -- The last refusal, interruption or failed later step.
    detail TEXT,
    -- One tracker item belongs to at most one request.
    reference INTEGER UNIQUE REFERENCES tracker_references(id),
    url TEXT,
    CHECK((state = 'attempted') = (attempted_at IS NOT NULL)),
    CHECK((state IN ('created','complete')) = (reference IS NOT NULL)),
    CHECK(state <> 'complete' OR detail IS NULL)
) STRICT;
UPDATE __diesel_schema_migrations SET version = '20261220000000' WHERE version = '20261205000000';
