# Remove the TJ Agents Agent Store importer: design

| Fact | Value |
| --- | --- |
| Status | Built in [#193](https://github.com/tjentic/tjentic/pull/193), 2 Dec 2026, documented in [when the session database is replaced](../../docs/sessions/README.md#when-the-session-database-is-replaced). Accepted by Tommy the same day ("yes approve the removal"). |
| Requirements | [requirements.md](requirements.md) |
| Item | [#191](https://github.com/tjentic/tjentic/issues/191) |
| Delivery | One pull request, [#193](https://github.com/tjentic/tjentic/pull/193) |
| Code read | `main` at `8a191a1`, 2 Dec 2026 |

### In 30 seconds

- The listener's `sessions import` command, the import module and its preview copy are removed. So is the launch `Origin`, which only told imported launches apart.
- The listener's numbered SQL files become one baseline, `tj/src/sqlite/schema.sql`, with no `origin` column. A database built from it records version 5.
- On open, version 5 is used as it is. Version 0 holding only Python's tables is copied to `.v0.bak` and has the baseline built in place, keeping its records. Any other older database, versioned or not, is copied to `.vN.bak` and replaced. A newer version is refused ([decision D1](#3-decisions)).
- Real-SQLite tests cover a new database, a replaced one, a failed copy, concurrent openers, Python's first use and a newer schema.

---

## 1. The boundary

| Inside | Outside | Talks to |
| --- | --- | --- |
| The listener's `sessions import` command and import module, its in-memory preview copy, the launch's origin, the listener's schema files and how `Store::open` treats another schema version | How TJentic records, binds and takes over launches. Python's own tables and its update copies. | Python's `src/tjentic/workflows/schema.sql`, which both sides apply, and `PRAGMA user_version` |

---

## 2. The plan

- `tj-listener sessions` has no `import` subcommand. The store has no import module, no `Store::snapshot` (only the import's dry run used it), and no helpers for reading another program's file.
- A launch no longer records an origin. `Origin` existed only to tell imported launches from TJentic's. With one value left it records nothing, so the domain type, its field and its row column go.
- The listener's tables are one baseline, `tj/src/sqlite/schema.sql`, written as the end state of the earlier files: pull-request waits and decisions with their views and trigger, sessions, launches without `origin`, claims, receipts and item requests. It builds on Python's `schema.sql`, whose `CREATE TABLE IF NOT EXISTS` keeps any tables Python already made. A comparison of tables, columns, indexes, triggers and views against the old chain's end state found no difference.
- `Store::open` reads `user_version` and, under the existing replace lock and in one write transaction:

| Found | What happens | Why |
| --- | --- | --- |
| 5 | Nothing | Already built, including by another opener that held the lock first |
| 0, empty | Build Python's tables and the baseline | A new database |
| 0, with only Python's tables, `items` keyed by `id` | Copy to `.v0.bak`, then build the baseline beside Python's tables | Python created them first. They are this schema's own, so their records stay. |
| 0, with anything else | Copy to `.v0.bak`, drop every view and table, then build both | An unversioned older layout, such as Python's original `items` keyed by name, or listener tables left at 0 |
| 1 to 4 | Copy to `.vN.bak`, drop every view and table, then build both | An older schema is replaced, never upgraded. That includes Python's workflow items and handoffs, which share the file. |
| Above 5 | Refuse, changing nothing | A newer build's data |

- The copy uses the existing verified `VACUUM INTO` copy, which is staged, synced, checked and renamed into place before anything changes. If it fails, the transaction never changes the database.
- Dropping runs inside the transaction with `PRAGMA defer_foreign_keys=ON`. Foreign keys are then checked at commit, when no table is left to violate them. Deferral alone doesn't make the order safe: a parent dropped before its child makes the child's row deletion fail with `no such table`, so tables go newest first. Views go first, then tables, and their indexes and triggers go with them. Python's own extra tables are dropped too, and Python creates them again on its next use.

---

## 3. Decisions

| Decision | Options | Chosen and why | Given up |
| --- | --- | --- | --- |
| D1: how an older database meets the new schema | (a) Add an upgrade step that drops the column. (b) Rewrite the baseline and replace any older database, keeping a copy. | **(b)**, by Tommy's rules: no compatibility by default, and while a schema is in development, rewrite the baseline and rebuild rather than add upgrade migrations (`personal:migrations`). Tommy's database is disposable development data. | Records in an older database don't carry over. They stay readable in the copy. |
| D2: how to replace it | (a) Delete the file and create a new one. (b) Drop every object inside the open transaction. | **(b)**. Python may hold the file open, and Windows can't replace an open file. A transaction also leaves the old database whole if anything fails. | None |
| D3: what version 0 means | Treat it as older, or as Python's first use | **Python's first use.** Python creates its tables before the listener may run, and replacing them would lose work Python recorded. | None |
| D4: keep `Origin` with one value | Keep it for a future second launcher, or remove it | **Remove.** No second launcher is planned, and one with a real need can add a column then. | None |

---

## 4. What could go wrong

| Risk | What is done |
| --- | --- |
| Records in the installed database disappear from TJ | They move to `.vN.bak`, which the docs name. Conversations stay findable through each client's own history. |
| The copy fails | Nothing is dropped, and `tj` stops with the error. Tested. |
| Replacement fails after the copy | It runs in one transaction, so the old schema and its records stay. |
| Several processes open an older database at once | The replace lock serialises them, and the second finds version 5 and does nothing. Tested with eight openers. |
| An older installed build opens a version 5 database | It refuses, as for any newer schema. Restoring the copy returns it. |
| Dropping by name | Names come from `sqlite_schema` and can't be bound, so each is quoted as an identifier. |

---

## 5. Tests

| Case | Done-when | Tier |
| --- | --- | --- |
| `a_new_database_is_built_at_this_schema_without_a_backup`, and opening it again adds nothing | 2 | integration, real SQLite |
| `an_older_schema_is_replaced_by_a_new_database_with_a_copy_beside_it`: a version 4 database with a launch marked `agent-store`, a view on it and a delivery becomes an empty version 5 database without `origin`. `.v4.bak` keeps version 4 and every record. | 3 | integration, real SQLite |
| `a_database_that_cannot_be_copied_is_left_as_it_was`, and it is replaced once the copy can be written | 4 | integration, real SQLite |
| `concurrent_openers_of_a_large_older_database_keep_one_copy` and `an_empty_copy_left_by_an_interrupted_replacement_is_replaced` | 3, 4 | integration, real SQLite |
| `an_unversioned_workflow_database_can_be_restored_after_concurrent_first_use` (Python's record stays in the live database and the copy) and `an_outstanding_legacy_writer_must_finish_before_the_replacement_can_take_its_copy` | 5 | integration, real SQLite |
| `an_unversioned_database_in_an_older_layout_is_replaced_with_a_copy`: Python's original `items`, and listener tables left at version 0 | 3 | integration, real SQLite |
| `a_newer_schema_is_refused_and_left_as_it_was` | 6 | integration, real SQLite |
| CI regenerates `schema.rs` from a newly built database | 7 | CI |
| No `import` subcommand remains, and the docs no longer offer one | 1 | review and `check-docs` |

The earlier upgrade tests are gone with the upgrades. The two that checked scan behaviour on a version 1 fixture, `an_unknown_wait_condition_is_never_dispatched_or_closed` and `signed_issue_numbers_reconcile_and_invalid_records_only_block_their_own_items`, now start from a new database. `a_closing_launch_keeps_its_open_marker_and_an_ended_one_drops_it` keeps the store's reads of closing and ended launches covered.

---

## 6. Running it

Nothing to run by hand. The first `tj` of the new build copies the installed database to `workflows.sqlite3.v4.bak` and starts a new one. To roll back, reinstall the earlier build and restore that copy.

---

## 7. Rust checklist

- Crates, wiring, dependencies, toolchain: unchanged. No `unsafe`.
- Modules: `sqlite::agent_store` removed. No module added.
- Visibility: `Store::snapshot` and `Store::import_agent_store` are no longer exported. The removed connection helpers were private. `clear` is a private connection extension.
- Domain types: `Origin` and `OriginError` removed. `Launch::restore` takes one argument fewer. No new value, entity, state or event.
- Ports: unchanged. `Requests::Guard` for the SQLite store is now the lock file itself, because the store always has a file.
- Row types: the launch row loses `origin`. Rows no longer derive `QueryableByName`, which only the import's by-name queries needed.
- Storage: Diesel, as selected. One baseline recorded in `user_version`, applied by `Store::build` in its one write transaction. No `diesel_migrations`, because Python shares the database.
- Errors: the import's `ImportError` removed. `OpenError` is unchanged: `Version` for a newer schema, `Backup` and `BackupFile` for a failed copy.
- Panics: none added.
- Tests: as above.

---

## 8. Open questions

None.

---

## 9. Status and change log

<details>
<summary>Change log</summary>

- 2 Dec 2026: proposed with a schema 5 migration that dropped the column, then changed the same day to a rewritten baseline that replaces older databases, by Tommy's rules on development schemas.
- 2 Dec 2026: accepted by Tommy and built in #193.
- 3 Dec 2026: after the merge, the plan says only the newest-first drop order protects the replacement, not deferred foreign keys, as #196 found; two stale names are corrected.

</details>

Not verified: the replacement of the maintainer's live database, which was deliberately left untouched. Code read at `8a191a1`.
