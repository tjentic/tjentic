# Remove the TJ Agents Agent Store importer: requirements

| Fact | Value |
| --- | --- |
| Status | Accepted by Tommy, 2 Dec 2026 ("yes approve the removal"). Built in [#193](https://github.com/tjentic/tjentic/pull/193). |
| Item | [#191](https://github.com/tjentic/tjentic/issues/191) |
| Decided | Tommy, 2 Dec 2026: TJentic will never import TJ Agents' data. His rules, as of the same day: no compatibility by default in his own projects, and while a schema is in development, rewrite its baseline and rebuild the database rather than add upgrade migrations. |
| Design | [design.md](design.md) |

### In 30 seconds

- TJentic drops its one-time importer of TJ Agents' Agent Store data, which nobody ran.
- The database schema becomes one baseline with no trace of TJ Agents, and TJ no longer upgrades databases.
- A database from an older schema is copied beside itself and replaced with a new, empty one.
- Proposed level: full, because a deployed schema and the Rust core's structure change.

---

## 1. The problem

TJentic still ships a one-time importer for TJ Agents' Agent Store database. Nobody ran it: TJ's database on the maintainer's machine has no imported records. The Agent Store program and its database are already deleted from that machine. The [migration rules](../../AGENTS.md#migrating-from-tj-agents) retire every TJ Agents trace. This command, the code behind it, the stored marker that told imported launches apart, and the upgrade steps kept for older databases now only add maintenance and test time to a schema still in development.

---

## 2. Who it's for

- Contributors to TJ's session store, who maintain and test code that no one runs.
- The maintainer, the only user, whose current database is disposable development data.

---

## 3. Goals

- No code path reads TJ Agents data, and no command offers to.
- The schema has no TJ Agents origin marker and no `agent-store` value.
- A database from an older schema is never upgraded. TJ keeps a copy of it and starts a new database.
- Work recorded by Python before the listener first runs is kept, because those tables are part of the schema.

---

## 4. Non-goals

- Carrying any record from an older schema into the new database.
- Changing how TJentic records sessions or launches today.
- Removing test inputs that only use old TJ Agents URLs as sample tracker references.
- Rewriting the migration plan's evidence records, which keep the import's evidence as history.

---

## 5. Constraints

- Python and the listener share the database. Python creates its own tables on first use, before the listener may have run.
- Nothing is deleted without a copy: the old database stays readable beside the new one.
- No one's live database is touched during development.

---

## 6. Done when

1. The importer command no longer exists, and nothing in TJ or its docs mentions it as available.
2. A new database is built at the current schema, with no copy, and opening it again changes nothing.
3. A database from an older schema, versioned or not, is replaced by an empty one at the current schema, workflow items and handoffs included. The copy beside it keeps the old schema and every record.
4. If the copy can't be written, the old database is left exactly as it was.
5. A database that Python started keeps Python's records when the listener first builds the schema.
6. A database from a newer schema is refused and left as it was.
7. All local and CI checks pass.

---

## 7. Blast radius and proposed level

**Full.** It changes the structure of the Rust core and a store schema that installed builds depend on. The vision puts both [at least full](https://github.com/tjentic/tjentic/blob/33a7f20e5dc1b5f57b895342a7333a26d16b955d/VISION.md#5-how-work-happens). The replacement is one-way for the installed database: its records move to the copy, and an older build needs that copy restored.

---

## 8. Links

- Item: [#191](https://github.com/tjentic/tjentic/issues/191). Pull request: [#193](https://github.com/tjentic/tjentic/pull/193).
- [Session store record](../../plans/migration/STORE.md), which holds the import's evidence.

---

## 9. Open questions

None.
