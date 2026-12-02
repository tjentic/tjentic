# Remove the TJ Agents Agent Store importer: design

| Fact | Value |
| --- | --- |
| Status | Proposed |
| Requirements | [requirements.md](requirements.md) |
| Item | [#191](https://github.com/tjentic/tjentic/issues/191) |
| Delivery | One pull request, [#193](https://github.com/tjentic/tjentic/pull/193), in draft until this is accepted |
| Code read | `main` at `8a191a1`, 2 Dec 2026 |

### In 30 seconds

- The listener's `sessions import` command, the import module and its preview copy are removed. So is the launch `Origin`, which only told imported launches apart.
- Schema 5 runs `ALTER TABLE launches DROP COLUMN origin` in the usual upgrade transaction, after the verified `.v4.bak` copy. The shipped 003 migration stays unchanged ([decision D1](#3-decisions)).
- Real-SQLite tests upgrade a schema 4 database with launches, claims and receipts, and check that a failed upgrade leaves schema 4.

---

## 1. The boundary

| Inside | Outside | Talks to |
| --- | --- | --- |
| The listener's `sessions import` command, the store's import module and its in-memory preview copy, the launch's record of which launcher created it, and the schema upgrade that removes the column | How TJentic records, binds and takes over launches; the Python launcher, which never called the import | The workflow database's `user_version` chain, which Python and the listener share |

---

## 2. The plan

- `tj-listener sessions` has no `import` subcommand. The store has no import module, no `Store::snapshot` (only the import's dry run used it), and no helpers for reading another program's file.
- A launch no longer records an origin. `Origin` existed only to tell imported launches from TJentic's, and with one value left it records nothing, so the domain type, its field and its row column go.
- Schema 5 is one statement, `ALTER TABLE launches DROP COLUMN origin`. It runs in the same write transaction and under the same upgrade lock as earlier steps, after the verified `.v4.bak` copy is taken. SQLite allows the drop because the column's CHECK belongs to the column itself, and no index, view or trigger names the column. The listener bundles SQLite 3.54.1, and `DROP COLUMN` needs 3.35.
- `003-sessions.sql` stays byte-identical. A fresh database runs 003 and then 005, so it ends with the same table text as an upgraded one. SQLite drops the column definition and its comment.
- `schema.rs` is regenerated from a migrated database, as the Diesel migration rule requires.

---

## 3. Decisions

| Decision | Options | Chosen and why | Given up |
| --- | --- | --- | --- |
| D1: how the `agent-store` value leaves the schema | (a) Edit 003 in place. (b) Add a migration that rebuilds `launches` with a CHECK allowing only `tjentic`. (c) Add a migration that drops the column. | **(c)**. Rewriting a migration that deployed data depends on is ruled out by `rust:persistence`, and `personal:migration-baselines` allows it only when no live installation needs the history, so (a) is out. (b) keeps a one-value column. Rebuilding the table also needs foreign keys off, because `worktree_claims` and `session_resumes` reference `launches`. | (c) can't be undone in place. Returning to the earlier build means restoring `.v4.bak`, as for every earlier upgrade. |
| D2: keep `Origin` with one value | Keep it for a future second launcher, or remove it | **Remove.** No second launcher is planned, and one with a real need can add a column then. | None |

---

## 4. What could go wrong

| Risk | What is done |
| --- | --- |
| The drop fails part-way | It runs in the upgrade's transaction: the database stays at schema 4 with its data, and the error stops `tj`. Tested. |
| An older installed build opens a schema 5 database | It refuses, as for any newer schema. Restoring `.v4.bak` returns it, and self-update moves the installed build forward. |
| A database that ran the import keeps its imported launches | They stay as ordinary launch history. The upgrade drops only the marker, which nothing reads, and `.v4.bak` keeps it. No such database is known: the maintainer's has no `agent-store` rows. |

---

## 5. Tests

| Case | Done-when | Tier |
| --- | --- | --- |
| `the_launch_origin_upgrade_keeps_launches_claims_and_resumes_and_a_schema_four_copy`: a schema 4 database with a session, a link, an ended launch the importer recorded, an open launch, a claim and a takeover receipt upgrades to 5. The records are unchanged, the column is gone, `.v4.bak` keeps schema 4 and the column, and the store reads both launches and the claim back. A new launch row inserts without the column. | 2, 3 | integration, real SQLite |
| `a_failed_launch_origin_upgrade_leaves_schema_four`: a view that reads the column blocks the drop. The database stays at schema 4 with its records, and the upgrade succeeds once the view is gone. | 4 | integration, real SQLite |
| `a_closing_launch_keeps_its_open_marker_and_an_ended_one_drops_it`: the store reads a closing launch as open and an ended one with a stale marker as closed. This replaces the import test that was the only check of those reads. | 2 | integration, real SQLite |
| CI regenerates `schema.rs` from a freshly migrated database, which shows a fresh database ends with the upgraded schema | 5 | CI |
| No `import` subcommand remains, and the docs no longer offer one | 1 | review and `check-docs` |

The three schema upgrade tests that lived beside the import move to `migrations.rs` unchanged.

---

## 6. Running it

Nothing to run by hand: the first `tj` of the new build upgrades the database and keeps `workflows.sqlite3.v4.bak`. To roll back, reinstall the earlier build and restore that copy.

---

## 7. Rust checklist

- Crates, wiring, dependencies, toolchain: unchanged. No `unsafe`.
- Modules: `sqlite::agent_store` removed. No module added.
- Visibility: `Store::snapshot` and `Store::import_agent_store` are no longer exported. The removed connection helpers were private.
- Domain types: `Origin` and `OriginError` removed. `Launch::restore` takes one argument fewer. No new value, entity, state or event.
- Ports: unchanged. `Requests::Guard` for the SQLite store is now the lock file itself, because the store always has a file.
- Row types: the launch row loses `origin`. Rows no longer derive `QueryableByName`, which only the import's by-name queries needed.
- Storage: Diesel, as selected. Schema 5 in the listener's `user_version` chain, applied by `Store::migrate` in its one write transaction.
- Errors: the import's `ImportError` removed. No new error.
- Panics: none added.
- Tests: as above.

---

## 8. Open questions

None.

---

## 9. Status and change log

<details>
<summary>Change log</summary>

- 2 Dec 2026: proposed, with the code in [#193](https://github.com/tjentic/tjentic/pull/193).

</details>

Not verified: an upgrade of the maintainer's live database, which was deliberately left untouched. Code read at `8a191a1`.
