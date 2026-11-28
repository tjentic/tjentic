-- Requests to create tracker items, recorded before the tracker is contacted. The id is derived
-- from the destination and content, so repeating a request finds its record.
CREATE TABLE item_requests(
    id TEXT PRIMARY KEY,
    provider TEXT NOT NULL, scope TEXT NOT NULL, destination TEXT NOT NULL,
    title TEXT NOT NULL, description TEXT NOT NULL,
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
);
