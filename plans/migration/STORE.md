# Session store and recovery

This record covers the move of TJ Agents' Agent Store and session recovery into TJentic. It compares the whole of [`tj-agents/agent-store` at `e74cf48`](https://github.com/tj-agents/agent-store/tree/e74cf48e45b24ef165f7281a984d60cfe8204032) (0.6.1), its callers in [`tj-agents/agent` at `fe0b3cb`](https://github.com/tj-agents/agent/tree/fe0b3cb82693e2b231f9cb0dbdc505db8ef32a9) and the recovery code in [`tj-agents/cli` at `7d650f8`](https://github.com/tj-agents/cli/tree/7d650f875704613e5296f35af9c7c680752ec85b) with TJentic `main` at `a3a440b`. The [migration plan](PLAN.md#current-checkpoint) holds the checkpoint.

## Standards evidence

The first version of this capability ([#12](https://github.com/tjentic/tjentic/pull/12)) ported Agent Store's Rust largely as written, and it did not meet the selected Rust standards. A follow-up refactor brings the session store, Agent Store import, conversation history, process table, workspace and session CLI code, plus the row helpers that the item store from [#13](https://github.com/tjentic/tjentic/pull/13) shares with them, to [`rust-standards@35878ff`](https://github.com/tjentic/rust-standards/tree/35878ff95e48b7677e54f59e14e23049e54897ec) and to the rules proposed in [rust-standards#9](https://github.com/tjentic/rust-standards/pull/9): type naming, entity restore, extension traits and dependency selection. It keeps every JSON key the Python side reads, every refusal message the tests check, and the deployed `003-sessions.sql`. The item store's tracker adapters (`azure.rs`, `github/issues.rs`, `project.rs`), its service and `cli/items.rs` have not yet been reviewed against the standards.

The refactor replaces hand-written code with maintained crates where one does the job: `easy-ext` for extension traits, `serde_with` for history fields read leniently, and `newtype-uuid` for launch ids. It changes these behaviours, each pinned by a test:

- **Launch ids are UUIDs** (`TypedUuid<Launch>`), and `--launch-id` takes one. TJentic's launcher already sends `uuid4`. TJ Agents wrote 32 hex digits (`uuid4().hex`, or 16 random bytes in `tj run`), which import as the same UUID and are stored hyphenated. Any other text refuses the import, naming the row. The installed Agent Store 0.2.1 database has no launches.
- **An upper-case session id imports as the lower-case handle.** Agent Store stored the text as given.
- **A launch bound to another host's session refuses the import**, naming the row, because the domain check that guards a live bind now also guards restored rows.
- **The open marker:** a closing launch keeps its marker on import, and a takeover clears it, as Agent Store did. An ended launch's marker is cleared, because an ended launch's tab cannot hold its session.
- **Rows naming a missing record** are refused in Agent Store's words: "links a missing reference", "binds a missing session", "owned by a missing session", "names a missing session" and "links a missing session or reference".
- **History fields of an unexpected type are read as absent**, as the `serde_json::Value` code did, so one mistyped field no longer hides a transcript line or a Codex thread.

Python follows [`python-standards@d052afb`](https://github.com/tjentic/python-standards/tree/d052afb82f6a400efe81d96dbced98f3ca985156), and the pinned `check-python-standards` passes on the branch.

## One owner for each operation

The Rust `tj-listener` binary now owns the session store, the legacy import and conversation discovery, as it already owned the workflow database schema. Python keeps the terminal. Every TJ-opened or TJ-recovered terminal runs through one managed launcher per host.

| Operation | Single implementation |
| --- | --- |
| Schema and its upgrade, with a verified pre-upgrade copy, one upgrader at a time | `listener/src/sqlite.rs` (`Store::open`, schema 3 in `sqlite/003-sessions.sql`); `Store::snapshot` for previews |
| Record a launch, bind or take over its session, refuse a live duplicate | `Store::open_launch` (`tj-listener sessions open`), used by `tj claude`, `tj codex` and `tj recover --resume` |
| Bind a new Codex thread once it exists; end a launch | `Store::bind_launch`, `Store::end_launch` |
| Link a session to a tracker item; list links | `Store::link`, `Store::linked`, `Store::items` (`tj sessions …`) |
| Claim, release and list worktrees | `Store::claim`, `Store::release`, `Store::claims` |
| Import an Agent Store database | `Store::import_agent_store` (`tj sessions import`) |
| List, search and resolve saved conversations | `listener/src/history/{claude,codex}.rs` and `tj-listener recover` |
| Start the native host in the recorded directory | `tjentic.sessions.lease.lease`, then the host's launcher in `sessions/claude.py` and `sessions/codex.py` |

The Python `Codex.search`, `Workspace` and raw `codex resume --no-daemon` path were removed with this change. Python's Codex app-server client remains for workflow turns and writer acquisition.

## Kept, redesigned and retired

| Agent Store capability | Decision | Reason |
| --- | --- | --- |
| Provider-scoped tracker references (`provider:scope:id`, GitHub and Azure URL parsing, opaque URLs, any lowercase provider) | **Kept** as `domain::tracker::Reference` with every legacy parsing test | Tracker selection stays explicit. Remote item creation (a later task) will reuse it. `RepositoryScope::from_remote_url` was **retired**: no caller remains, and a Git remote must not choose the tracker ([agent-store#26](https://github.com/tj-agents/agent-store/pull/26)). |
| Sessions and tracker items independent, many-to-many links with an advisory role | **Kept** | A session can exist with no item and an item with no session. Relinking changes only the role. |
| Session host | **Redesigned** to the closed set Claude and Codex, native id a UUID | TJentic supports these two hosts. The import refuses, naming the row, rather than silently dropping any other host. |
| Managed launches (launch id, wrapper PID and start time, terminal, title, item, parent, open marker) | **Kept**, recorded by the launcher before the native host starts | The wrapper is the TJ process holding the terminal. A reused PID is distinguished by its start time. |
| Separate `launch` / `register --launch-id --require-unowned` / `resume` commands | **Redesigned** as one atomic `sessions open` | TJ, not a host hook, starts every managed terminal, so the launcher knows the session id (or, for a new Codex thread, binds it on exit). Takeover still compares recorded identities, moves exactly the previous launch's claims, records a receipt and closes the old open marker in one transaction. An exact retry with the same launch and wrapper returns the same binding. |
| Guarded resume liveness | **Redesigned** inside the store transaction | The store reads the previous wrapper's PID and start time while it holds the write lock. An unreadable process table, or a process whose start time cannot be read, refuses the takeover rather than treating the owner as stopped ([agent#126](https://github.com/tj-agents/agent/issues/126)). Claude's own `sessions/<pid>.json` record refuses a session open outside TJ. Codex must grant the writer for the requested native thread before the managed terminal opens. |
| Worktree claims | **Kept** with the exact active-binding rule, idempotent claim, owner-only release and takeover transfer | Claims survive ending and re-registration. TJ has no cleanup command yet. Any later cleanup must consult them ([cli#95](https://github.com/tj-agents/cli/issues/95)). |
| Closing state (`mark-closing`) and `set-open` | Closing state **kept** for imported data, which still blocks takeover. The commands were **retired**. | No TJentic caller asks a wrapper to close. The open marker is written by the launcher. |
| `sessions --title`, unique titles | **Retired** | Only `tj start` used them. TJ addresses sessions by id. |
| SessionStart/SessionEnd registration hooks | **Retired** | The managed launcher records launches, and native history finds sessions started outside TJ. Ending on tab close hid sessions from recovery ([agent#160](https://github.com/tj-agents/agent/issues/160)); TJ lists ended sessions. |
| JSON CLI with schema version and exit codes 0–5 | **Redesigned** as `tj-listener sessions …` and `tj sessions …`, one JSON document on success and one plain-text line on failure | The only consumer is TJ itself. |
| Separate SeaORM database | **Retired**, merged into `workflows.sqlite3` schema 3 | One database and one migration chain beside the listener's waits and receipts. This was decided without a SeaORM or SQLx standard selected: `tjentic/rust-standards` had not carried over TJ Agents' `seaorm` and `rust-sqlx` plugins. Revisit once they are ported. The installed Agent Store 0.2.1 database cannot be opened by the 0.6.1 build ([agent-store#18](https://github.com/tj-agents/agent-store/pull/18) renamed its migrations), so the importer reads both formats directly. |
| `cr` transcript search (CLI) | **Redesigned** in `history/claude.rs` and through Codex's own `thread/list` and `thread/search` | It reads the profile the host uses, keeps a torn last line incomplete rather than failing, skips subagent transcripts, prefers a custom or AI title, and limits results to the project's registered worktrees unless `--all`. A missing directory is reported, never replaced by the caller's ([cli recovery](https://github.com/tj-agents/cli/blob/7d650f875704613e5296f35af9c7c680752ec85b/src/cr/mod.rs#L347-L368) fell back silently). |

## Native behavior found while proving recovery

- **Claude can keep a resumed session’s original system prompt.** The managed launcher now rebuilds the native prompt and appends the current TJ instructions. An immediate first turn can precede the local MCP connection, so the native test submits a prompt immediately after recovering a conversation started outside TJ and checks for exactly one copy. The later connected request also verifies the workflow tool. [Native comparison and regression](https://github.com/tjentic/tjentic/commit/43eb9cd)
- **Codex reports an active writer without identifying its frontend.** In Codex 0.172.0, the daemon can retain a thread after its last terminal closes. A plain `codex resume --last` can then attach without changing the thread's update time or putting its UUID on the command line. A second TJ terminal was able to submit into that thread while the plain terminal was still open. TJ now requires Codex to grant the writer for the exact native UUID on every platform. Managed Codex terminals, including handoff recipients, run with `--no-daemon`. Closing their tab or exiting normally releases the writer and the same UUID can immediately reopen. A refused attempt records `not-started`. If a thread opened by a plain Codex terminal remains in the shared daemon after exit, finish other Codex work, run `codex app-server daemon stop` and retry. On Codex 0.172.0, `daemon restart` reported success while the writer remained held. Stopping the profile’s daemon released it. TJ leaves daemon control to the user.
- **An idle `tj codex` and a plain Codex terminal can share a directory.** Codex assigns the native thread ID. For a fresh managed launch TJ includes its existing launch UUID in the configured developer instructions. On orderly exit it reads the CLI threads' rollout paths reported by Codex and binds only a single root thread containing that exact developer message. A user quotation, a fork, or several matching threads cannot claim the launch. Directory and creation time only narrow the search.
- **Trust stays with each host.** TJ writes no trust record. With trust revoked, Claude resumed without asking and the record stayed revoked. Codex's own `codex resume` re-trusted the directory, with or without TJ. TJ's writer check alone left it untrusted.

## Incidents and their regression tests

| Incident | Test |
| --- | --- |
| A second native session took over a bound launch ([agent-store#21](https://github.com/tj-agents/agent-store/issues/21)); concurrent first bindings ([#28](https://github.com/tj-agents/agent-store/pull/28)) | `sessions::concurrent_resumes_of_one_session_bind_exactly_one_terminal`; `bind` conflict in `sessions::a_new_codex_launch_binds_its_thread_once_known_and_later_resumes_as_managed` |
| Recovery left claims on the old launch ([#27](https://github.com/tj-agents/agent-store/pull/27)); open marker written separately | `sessions::a_live_tj_terminal_refuses_a_second_resume_and_a_stopped_one_hands_over_its_claims` |
| An ended owner could not be replaced ([#23](https://github.com/tj-agents/agent-store/pull/23)) | `domain::session::tests::a_cleanly_ended_session_can_reopen_from_a_still_running_wrapper`, `ending_a_terminal_keeps_the_session_resumable_and_listed` |
| A failed liveness probe was read as "dead" ([agent#126](https://github.com/tj-agents/agent/issues/126)) | `domain::session::tests::unknown_liveness_never_counts_as_stopped` |
| A reused PID counted as the old process | `processes::tests::this_process_is_running_and_a_shifted_start_time_is_not`, `history::claude::tests::a_live_record_counts_only_for_its_original_process` |
| A child inherited its parent's session identity ([cli#99](https://github.com/tj-agents/cli/issues/99), [agent#173](https://github.com/tj-agents/agent/issues/173), [agent#212](https://github.com/tj-agents/agent/issues/212)) | `Host.child_environment`; `test_recover_resumes_through_the_managed_terminal_in_the_recorded_directory`, `test_launch_resumes_in_the_recorded_directory_with_tools_and_identity` |
| Ending on close hid sessions from recovery ([agent#160](https://github.com/tj-agents/agent/issues/160)) | `sessions::ending_a_terminal_keeps_the_session_resumable_and_listed`, `a_terminal_stopped_by_shutdown_is_listed_as_interrupted` |
| A missing worktree fell back to the caller's directory | `sessions::a_missing_directory_or_unknown_session_launches_nothing`, `test_resume_refuses_a_missing_directory_before_opening_claude`, native harness |
| Worktree ownership competition and release after the directory is gone ([agent-store#16](https://github.com/tj-agents/agent-store/pull/16)) | `sessions::claims_require_the_exact_active_binding_and_resist_competitors` |
| Bare ids guessed the tracker from Git ([#26](https://github.com/tj-agents/agent-store/pull/26)) | `domain::tracker::tests::bare_id_without_a_selected_tracker_is_refused` and the reference suite |
| An upgrade could not open an older database; renamed migrations ([#18](https://github.com/tj-agents/agent-store/pull/18)) | `import::the_installed_v0_2_store_imports_once_beside_existing_workflow_receipts`, `import::the_pinned_v0_6_store_brings_launches_claims_and_receipts` |
| A failing migration must leave the previous schema | `import::a_failed_session_schema_upgrade_leaves_version_two_and_its_receipts`, existing `migrations::*` |
| A live older Codex frontend was proposed for resume ([agent#207](https://github.com/tj-agents/agent/issues/207)) | `test_codex_session_still_loaded_elsewhere_is_refused_not_attached`, native harness |

## Independent review

An L2 review (Opus, xhigh) of the first pushed revision found one blocker and four important issues. All were fixed, each with a regression test, before this was marked ready:

| Finding | Fix |
| --- | --- |
| The Codex writer refusal turned off after a previously managed session was opened or retried | Every resume acquires the native writer. A held thread stays refused until released, regardless of launch history. `test_codex_session_still_held_elsewhere_stays_refused_on_retry`, `test_previously_managed_codex_requires_the_native_writer_to_be_released` |
| The original workflow database had schema version 0 and could upgrade without a backup. A legacy writer could also commit between backup and migration. | A database with schema objects gets a backup even at version 0. SQLite reserves the write transaction before a second connection copies the last committed state. The migration tests restore a receipt after concurrent first use and after a blocked upgrade is retried. |
| A failed native executable launch was recorded as a managed run. | The lease records a started host only once the OS creates its process. The missing-executable tests cover Claude and Codex after preflight. |
| The pre-upgrade copy was not serialised: under eight concurrent openers it held schema 3 in 20 of 20 trials at 8 MB, and a failed copy disabled it for good | One upgrade lock around check, copy and migrate. The copy is staged, its schema checked, then renamed. The reviewer's reproduction now reports 0 of 20. `concurrent_upgrades_of_a_large_database_keep_a_schema_two_copy`, `an_empty_copy_left_by_an_interrupted_upgrade_is_replaced` |
| Exact lookup ignored Codex threads created through the app server or `exec` (handoffs, workflows) | `sourceKinds` on `find`. `threads_created_through_the_app_server_resolve_exactly` |
| A new terminal could bind another terminal's thread | Match the launch's exact developer message against the native rollout. `test_new_codex_terminal_records_only_the_thread_it_created` |
| `import --dry-run` upgraded the real file | The dry run imports into a migrated in-memory copy. `a_dry_run_leaves_the_workflow_database_untouched` |
| Minor: zero start time read as stopped on Windows; one vanished transcript or a broken Codex failed a listing | Zero is unknown; a vanished transcript is skipped; Codex errors are reported and Claude results still listed. `recovery_lists_claude_when_codex_history_is_unavailable` |

The reviewer then verified those fixes, confirmed that each new test fails on the earlier code, and found one more important regression and four gaps:

| Finding | Resolution |
| --- | --- |
| Closing a `tj codex` tab left an open store launch | The launcher ends the launch on hang-up or terminate. The native harness checks the recorded end, refusal while Codex retains the writer and recovery after release. |
| A plain `codex resume` that sends nothing could sit beside a TJ terminal | Process inspection refuses it. `a_plain_codex_terminal_resuming_the_session_is_refused`; native harness |
| Imported launches, a legacy end reason, or manual closure could count as permission to attach | Launch history remains intact. The native writer decides whether a session can reopen. |
| One malformed thread blocked `tj codex` | Skipped when checking launch receipts |
| A new terminal that sends nothing could still bind a plain `codex` thread created at the same moment in the same directory | The launcher now supplies its existing launch UUID. The native harness verifies both the idle terminal and a managed terminal that submits a prompt. |

## Data migration rehearsal

Both formats were rehearsed on disposable copies before any live cutover. The live databases were copied with SQLite's backup API.

- **Live Agent Store 0.2.1 and TJ workflow schema 2** (this machine, 28 November 2026, repeated on the reviewed build). `sessions import --dry-run` reported 20 sessions, 3 links and 3 references and left the workflow file byte-identical at schema 2. The import then added all 20, with identical host, id, directory and title, plus the 3 links. A second run added nothing and wrote its own backup. All 11 workflow tables, including the listener's waits and decision receipts, matched the pre-upgrade copy row for row. The legacy file's bytes were unchanged. `tj workflow status` read an existing item from the upgraded copy. The installed 0.0.0 listener refused the schema 3 copy, and restoring `workflows.sqlite3.v2.bak` let it open again.
- **Agent Store 0.6.1 as written by the `e74cf48` binary.** The legacy CLI created a launch, a guarded registration, a claim, a resume to a second launch, two links and an ended Claude session. The import brought over both launches with their open markers, the claim under the new launch, the takeover receipt, the links with their roles and the ended state. The workflow rows were unchanged.

Automated tests reproduce both formats (`listener/tests/it/import.rs`). No live database was changed by the rehearsal. During development, an unisolated smoke test briefly upgraded the live workflow database. It was reverted the same minute from a backup taken just before, and a dump comparison confirmed the result was identical. The test suite now isolates all state and profiles (`tests/conftest.py`). The cutover remains a decision for review.

## Installed acceptance

`scripts/verify_native_recovery.py` installs nothing itself. CI installs the candidate wheel and pinned clients. It drives real `codex` and `claude` terminals against a loopback model endpoint with disposable profiles:

1. Start a Codex session with `tj codex` in a linked worktree, a Codex session with plain `codex` in another repository, and a Claude session with plain `claude` in a second linked worktree. None has a tracker item.
2. Kill every TJ, Codex and Claude process and the Codex daemon.
3. From an unrelated directory, find all three with `tj recover --all`, by phrase, and by project scope.
4. Resume each with `tj recover --resume`. The first model request must name the original directory, offer `watch_pull_request`, carry TJ's handoff instructions, and contain every selected standard. A project without a selection must contain none.
5. Refuse a duplicate resume of each, one of two concurrent resumes, a Claude session open outside TJ, a Codex session open with `codex resume <id>` or `codex resume --last`, a session retained by the Codex daemon, and a deleted worktree. Close a managed Codex tab, recover the same UUID, exit normally, and recover it again without restarting the native daemon.
6. Revoke trust and resume again. TJ must not grant trust itself.

On Arch Linux, with Codex 0.172.0 and Claude Code 2.1.332, every step passed (exit 0) at `ce26857` and again on each reviewed build. The CI job passed the same run on Ubuntu with Claude Code 2.1.296. Windows native recovery is unverified, because the harness needs a POSIX terminal. Rust and Python tests run on Windows in CI. Acceptance on Windows means the same six steps under ConPTY with a Windows profile.

A separate Linux handoff check used the installed wheel, Codex 0.172.0, Claude Code 2.1.332, and a scripted loopback model. Each native recipient accepted its transfer in the recorded directory. Its first request contained the selected project standard and TJ instructions, and a concurrent `tj recover --resume` of its UUID refused a second writer. Codex advertised the deferred TJ namespace on its first request and listed `watch_pull_request` in `/mcp verbose`. Claude exposed the tool after its MCP connection completed. Both hosts called it with a malformed issue URL. Their next native requests carried the Rust listener’s validation error, `expected https://github.com/OWNER/REPO/issues/NUMBER`. Codex used one-time native approval and the disposable Claude profile allowed this specific tool.

## Follow-ups

- Recheck recipient routing when combining the explicit destination-host change. Recipient tabs now start the prepared native invocation through the same exclusive lease and process launcher as recovery. A retried offer reuses its recorded session and reconciles an existing native prompt before resubmission. The portable regression holds each recipient open, attempts a second writer, and checks its accepted receipt and closed launch.
- A new Codex session binds to its launch only when its terminal exits. A killed `tj codex` terminal leaves its thread unbound until its first resume. Sessions without a positive launch receipt remain discoverable in native history and can be registered on an explicit resume.
- Codex does not expose the owning frontend in its active-writer response. Reconsider reattachment only when a host-supported check can positively identify an unoccupied writer. Exercise the `--last` case with any proposed change.
- Process inspection of an explicitly named session was verified only on Unix. Native writer acquisition remains mandatory on every operating system.
- Report the two native behaviors above upstream if they persist in newer Codex and Claude releases. Re-run the harness on each client update.
