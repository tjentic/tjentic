# Remove the TJ Agents Agent Store importer: requirements

| Fact | Value |
| --- | --- |
| Status | Proposed |
| Item | [#191](https://github.com/tjentic/tjentic/issues/191) |
| Decided | Tommy, 2 Dec 2026: TJentic will never import TJ Agents' data |
| Design | [design.md](design.md) |

### In 30 seconds

- TJentic drops its one-time importer of TJ Agents' Agent Store data, which nobody ran.
- Existing databases upgrade and keep every session, link, launch, claim and takeover record, with a copy taken first.
- Proposed level: full, because a deployed schema and the Rust core's structure change.

---

## 1. The problem

TJentic still ships a one-time importer for TJ Agents' Agent Store database. Nobody ran it: TJ's database on the maintainer's machine has no imported records. The Agent Store program and its database are already deleted from that machine. Every other TJ Agents trace is being retired, as the [migration rules](../../AGENTS.md#migrating-from-tj-agents) require. This command, the code behind it and the stored marker that told imported launches apart now only add maintenance and test time.

---

## 2. Who it's for

- Contributors to TJ's session store, who maintain and test code that no one runs.
- Anyone whose installed TJ already has a workflow database. That database must keep working.

---

## 3. Goals

- No code path reads TJ Agents data, and no command offers to.
- Nothing TJ stores refers to TJ Agents as a source of records.
- Existing databases upgrade cleanly and keep every session, link, launch, worktree claim and takeover receipt.

---

## 4. Non-goals

- Changing how TJentic records sessions or launches today.
- Removing test inputs that only use old TJ Agents URLs as sample tracker references.
- Rewriting history in the migration plan's evidence records, which keep the import's evidence as history.
- Rewriting the text of a migration installed databases already ran. It records the schema as it shipped, `agent-store` value included, and a later step removes what it added.

---

## 5. Constraints

- Installed builds already hold databases at the current schema, so their recorded upgrade history must stay valid.
- An upgrade keeps a verified copy of the database it replaces, as every earlier upgrade does.
- No one's live database is touched during development.

---

## 6. Done when

1. The importer command no longer exists, and nothing in TJ or its docs mentions it as available.
2. A database at the current schema, holding sessions, links, launches, a claim and a takeover receipt, upgrades. Every record survives, and TJ reads the launches and claims back.
3. The pre-upgrade copy keeps the old schema and the same records.
4. An upgrade that fails leaves the database at its previous schema, with its records unchanged, and succeeds once the obstacle is gone.
5. A fresh database and an upgraded one end with the same schema.
6. All local and CI checks pass.

---

## 7. Blast radius and proposed level

**Full.** It changes the structure of the Rust core and a store schema that installed builds depend on. The vision puts both [at least full](../../VISION.md#5-how-work-happens). The upgrade is a one-way door for an existing database: after the upgrade, an older build refuses the newer schema until its copy is restored.

---

## 8. Links

- Item: [#191](https://github.com/tjentic/tjentic/issues/191). Pull request: [#193](https://github.com/tjentic/tjentic/pull/193).
- [Session store record](../../plans/migration/STORE.md), which holds the import's evidence.

---

## 9. Open questions

None.
