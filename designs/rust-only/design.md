# Design: one `tj`, in Rust, with no Python

| Fact | Value |
| --- | --- |
| Status | Proposed, 4 Dec 2026 |
| Level | Full, confirmed by Tommy on 4 Dec 2026 |
| Requirements | [requirements.md](requirements.md), accepted by Tommy on 4 Dec 2026 |
| Item | [#330](https://github.com/tjentic/tjentic/issues/330), with [#331](https://github.com/tjentic/tjentic/issues/331) |
| Follows | [Core design](../core.md): §2.1 package layout, §2.2 modules, §3.1's "Claude's own screen" column, step 2g and step 2h |
| Departs from | Core §6's build order and its "Running the Rust sessions before cutover", §2.5's "Who migrates", and step 8; the [review gate design](../review-gate/design.md)'s D6, one fixed lane for every review |
| Code read | `main` at `f2ac792`, 4 Dec 2026 |

### In 30 seconds

- **One branch, seven stages, one merge.** The work is built on a branch, `rust-only`. Each stage is a pull request into it, with its own review. `main` takes the whole branch once, at the switch. `main` is frozen until then, so your installed `tj` doesn't change while it's built.
- **Rust has its own database file.** It never opens Python's. The first run of the Rust `tj` moves Python's file aside.
- **Every command starts the same way.** `main` reads once which client and conversation is calling. The command then runs that client's side through one port, with a Claude adapter and a Codex adapter.
- **Every session loads exactly the pinned plugins**, from TJ's own copies, or refuses to start and names the plugin.
- **Install and self-update use `cargo install` from Git**, as they used `uv` before.
- **A review's lane comes from what the pull request changes:** L1 for a design, L2 for critical code, L4 for other code and documents. The agent being reviewed can't choose it.

## 1. Boundary

**Inside:**
- **Every command people and agents use:** `claude`, `codex`, `handoff`, `recover`, `sessions`, `item`, `review`, `report`, `lanes`, `selection`, the self-update, and the hidden `runtime` and `mcp`.
- **The rest of the build:**
  - TJ's own store;
  - the plugin copies and the pin check (core step 2h, and #331);
  - process groups and the terminal's foreground (core step 2g);
  - the installer, self-update and CI.
- **Review lanes by kind,** and the review settings nested in one `[review]` table.
- **What gets deleted:** `src/tjentic`, the Python tests, `pyproject.toml`, `uv.lock`, `MANIFEST.in` and the name `tj-listener`.

**Outside:**
- **Core steps 3 to 7 and 9.** These are the drivers, the relay, live reload, delegation and TJ's own view.
  - The Claude launcher here is core §3.1's "Claude's own screen" column. The Codex launcher opens Codex's terminal as Python does today.
  - The drivers replace both later, behind the same port.
- **Items with their own designs:**
  - the task loop, [#334](https://github.com/tjentic/tjentic/issues/334);
  - `tj status`, [#318](https://github.com/tjentic/tjentic/issues/318);
  - the dashboard, [#319](https://github.com/tjentic/tjentic/issues/319);
  - the session lifecycle, [#151](https://github.com/tjentic/tjentic/pull/151), whose build follows this design's stages.
- **Step 2h's switch from `ureq` to `reqwest`.** The downloads here run on the runtime's blocking pool with `ureq`, which TJ already uses. The switch waits for step 4a, which needs asynchronous HTTP to follow the marketplace.

**Talks to:**
- Claude Code and Codex, at the versions `clients.toml` pins;
- GitHub: the marketplace, revision tarballs, `git ls-remote` and your `gh` token;
- Kitty, for tabs;
- the clients' own history folders.

## 2. Plan: how TJ works once built

### 2.1 One entry: who is calling

- **`main.rs` reads the environment once and builds a `Caller`.** A `Caller` holds the client, the conversation ID and the worktree of the current folder. The client comes from `TJ_HOST` when the launcher set it. Otherwise it comes from whichever marker is set: `CLAUDE_CODE_SESSION_ID` or `CLAUDECODE=1` for Claude, `CODEX_THREAD_ID` for Codex. With both markers and no `TJ_HOST`, `Caller` fails, naming both. This is Python's `Host.current` rule, which works. Reading it once in `main` gives every command the same answer, and no command works it out again.
- **Outside a session, a `Caller` has no client.** A command that needs one says so. Only `--host` names a client from a plain shell, as `tj handoff` and `tj review` take it today.
- **`main` resolves the folders, using `dirs`:**
  - TJ's state folder: `$XDG_STATE_HOME/tjentic`, or `%LOCALAPPDATA%\tjentic`;
  - its settings folder: `~/.config/tjentic`, or `%APPDATA%\tjentic`;
  - each client's profile: `CLAUDE_CONFIG_DIR` or `~/.claude`, and `CODEX_HOME` or `~/.codex`.

  No command takes these as flags, as the requirements' goal 5 asks. Today Python passes them in.
- **`cli` is the command module.** It turns arguments into one domain call and prints the result in one way:
  - tables through `comfy-table`, and `--json` where a command offers it;
  - errors as `tj: <message>`, followed by each source;
  - exit status 0 when done, 1 when refused or failed, and 2 for a usage error, from `clap`.

### 2.2 One port, two clients

- **`domain::client::Client` is the only client type.** `domain::owner::Host` goes. It was a second copy, kept because Python's strings used it.
- **Work that differs by client goes through one port, `domain::session::ports::Screen`.** `claude::Screen` and `codex::Screen` implement it. The port covers:
  - the command line and environment that start or resume the client's own screen, its plugins and TJ's tools included;
  - where the client keeps its transcripts;
  - how a notice reaches it.

  The session service never asks which client it has. That's core §3.1's rule. The drivers of core steps 3 and 6 later implement the same operations on `Driver`.
- **A command means the same from either client.** `tj review` runs its reviewer on the client its settings name, whichever client called it. That's Claude today. A Codex reviewer stays refused, as now, until Codex can be confined to the checkout.

### 2.3 Starting a session

`tj claude [--resume ID]` and `tj codex [resume ID]` each do the same steps:

1. **Check for an update** (2.6).
2. **Read the project's plugin selection.** This is step 2b's rule, already in Rust's `project::selection`.
3. **Ask the runtime for the marketplace's default-branch commit.** The runtime reads it with a conditional request. When GitHub can't be reached, it uses the commit last read, which the store keeps.
4. **Make sure each pinned revision is on disk** (2.4), and write this session's `loaded` rows.
5. **Check every selected plugin's revision against its pin.** A revision that is missing, or isn't the pinned commit, refuses the start. The refusal names the plugin, the pinned commit and what was found, and is recorded as a `Report` that `tj report` lists.
6. **Start the client.** This step:
   - starts the runtime if it isn't running (step 2f's `ensure`);
   - records the launch;
   - starts the client in the foreground, in its own process group (step 2g);
   - sets `TJ_HOST` and the client's own session ID in the client's environment, and removes any parent session's markers.

How each client is started:

| Part | Claude | Codex |
| --- | --- | --- |
| Conversation | `--session-id <id>` or `--resume <id>`, with `--system-prompt-snapshot off` | `codex` or `codex resume <id>`, with `--cd <worktree>` |
| TJ's instructions | `--append-system-prompt`, plus `--disallowedTools` as Python passes today | `-c developer_instructions=…`, as Python passes today |
| Plugins | `--plugin-dir` on each pinned revision's folder. `--settings` sets every selected `<plugin>@tjentic` in `enabledPlugins` to `false`, so Claude's own copies never load ([question 1](#9-open-questions)). | `-c plugins."<plugin>@tj".enabled=true` for TJ's copy of each, and `false` for every other copy of it (core §3.2) |
| TJ's tools | `--mcp-config` naming `tj mcp` | `-c mcp_servers.tj…` naming `tj mcp` |
| Notices | TJ's monitor plugin, which is built into the binary and written once into the state folder, then passed as one more `--plugin-dir` | `codex app-server daemon start` and `codex queue`, as today. The check that the thread exists and is in the item's worktree moves from Python into Rust's `history`. |
| Model and effort | The lane's, for a session `tj handoff` started. Otherwise the client's own default. | The same |

### 2.4 Plugins at their pins

This is core step 2h, built as written there except for the `reqwest` switch:
- The `revisions` adapter downloads each pinned commit's tarball once. It unpacks it in a staging folder, then renames it into `revisions/<plugin>/<commit>/`, so a cut-off download never leaves a folder behind.
- For Codex, the runtime writes the tree into Codex's cache as `plugins/cache/tj/<plugin>/<generation>/`.
- A session's `loaded` rows protect every folder it uses. The runtime deletes a folder once no open session's rows name it.

**TJ never writes Claude's `installed_plugins.json` or Codex's `config.toml`.** That is how #331 can't happen again. A stale record that Claude or Codex keeps no longer decides what a TJ session loads, because TJ passes the folders itself and turns the clients' own copies off.

### 2.5 Handoff and notices

- **`tj handoff` keeps every behaviour in the [workflows topic page](../../docs/workflows/README.md#hand-off-a-task):** offering, accepting, retrying, `--to` and `--next`, refusing to move work a session owns, and the reference forms it matches. It is rewritten in Rust and passes the routing cases from [PR #11](https://github.com/tjentic/tjentic/pull/11).
- **Ownership and transfers are Rust tables, with the rules in `domain::item`.** The `pr_eligible` view, which joined Python's tables in SQL that no Rust test reached, becomes a domain query with unit tests.
- **A recipient opens in a Kitty tab, through the `terminal` adapter (core §2.2).** It runs on the lane's model and effort for either client. A handoff from Claude can go to Codex, and back.
- **A pull-request notice reaches either client with no Python.** For Codex, the preflight check runs in Rust. For Claude, the monitor plugin shows it.

### 2.6 Install and self-update

- **Install:** `cargo install --locked --git https://github.com/tjentic/tjentic.git --branch main tj`, which puts `tj` in `~/.cargo/bin`.
- **The update check before a session:** `tj` compares the commit it was built from with what `git ls-remote` reports for `main`. It reads its own commit from Cargo's record of the install, `$CARGO_HOME/.crates2.json`, which stores the Git source with its full commit.
- **When it's behind:** `tj` rebuilds with the same command, with Cargo's build folder under `~/.cache/tjentic/target`, checks the new build's commit, then runs the new `tj` with the same arguments.
- **Everything else the [self-update design](../self-update.md) accepted is kept:**
  - when it can't check or can't update, it refuses and says why;
  - it refuses on Windows, as now;
  - a checkout run in place starts as it is.

  Only the builder changes, from `uv` to `cargo`.

### 2.7 The store

- **Rust's database is `tj.sqlite3` in TJ's state folder.** It is a new file, so no build of this branch can touch Python's `workflows.sqlite3` while you work on it.
- **Its schema is one baseline migration under `migrations/`, embedded with `diesel_migrations`.** This is a development schema, so the baseline is rewritten, not carried forward, as `personal:migrations` says. You confirmed TJ's data is disposable when you accepted the requirements.
- **The baseline holds only what Rust uses, with typed columns:**
  - sessions, launches and claims;
  - items, ownership and transfers;
  - pull-request waits;
  - messages and receipts;
  - reports;
  - lane decisions;
  - the step 2h tables: `pins` and `loaded`.
- **On the first run of the switched `tj`,** an existing `workflows.sqlite3` is renamed to `workflows.sqlite3.bak` and never opened. Its WAL and SHM files are renamed with it.
- **A `tj.sqlite3` from a newer build is refused,** naming the version it has.
- **Removed:** `include_str!` of Python's schema, `is_python_only`, `stored.rs`'s tolerance for rows Python wrote, and the fake `command` and `phase` values Rust wrote into Python's `items`.

### 2.8 Review lanes

- **`domain::lane` is the one lane module.** It holds `Lane`, the `Ladder` that turns a lane into a client's model and effort, and the fixed rules that give TJ's own work its lane. Review, handoff and the launchers all ask it. Python's `lanes.py` goes.
- **`domain::review::Subject` is what a pull request changes:** `Documents`, `Code`, `CriticalCode` or `Design`. Its `lane()` is fixed:

  | Subject | Lane | Why, from `agent:lanes` |
  | --- | --- | --- |
  | `Design` | L1 | An independent evaluation of a consequential design |
  | `CriticalCode` | L2 | High-stakes review within an established approach |
  | `Code` | L4 | Ordinary review |
  | `Documents` | L4 | Ordinary review |

  A pull request takes the highest lane among its paths. The agent being reviewed can't change it, which keeps D6's reason and drops its single lane.
- **Each changed path gets a subject:**
  - under `designs/`: `Design`;
  - matching one of the `critical` patterns: `CriticalCode`;
  - ending in `.md`: `Documents`;
  - anything else: `Code`.

  The settings are read at the base branch's head, as now, so a pull request can't reclassify itself.
- **The settings are one table:**

  ```toml
  [review]
  code = "dev:review"
  documents = "documentation:review"
  design = "design:review"
  critical = ["src/**"]
  ```

  - Each key names the procedure for its subject. A missing one falls back to `code`, then to TJ's default, as `review-documents` does now.
  - The old top-level `review` and `review-documents` keys are refused with an error that names the table. There is no alias.
  - This repository's file changes in the same stage. It is the only one with those keys: the other 18 tjentic repositories set only `merge`, checked on 4 Dec 2026.
- **`design:review` doesn't exist yet.** It would be a task skill in design-standards that runs `design:write`'s step 6. Until it exists, this repository sets no `design` key, and a design's pass follows TJ's default procedure on L1. Its brief goes to Tommy when stage 8 starts.
- **The review's comment names the subject, lane, model and effort.**
- **Cost:** an L1 pass uses Opus at xhigh, so each round on a design costs more. That's a trade for fewer rounds: #280 took 23 rounds at L4.

### 2.9 What goes

| Removed | Why |
| --- | --- |
| `tj workflow` | Codex only and rarely used. The loop is redesigned for both clients in #334. |
| `tj plugins update`, `tj plugins check`, `tj standards` | The launch-time pin check (2.3) replaces them, as core §3.4 says |
| `--state`, `--config`, `--python`, `--claude-profile`, `--codex`, `--listener`, `--profile` | `main` resolves each one itself (2.1) |
| The `register` fingerprint shim, the wait for an older `serve`, the `ensure` fallback, `review --plugin` and the "older TJ" folders | Shims for older builds, which the [rule](https://github.com/tjentic/personal-standards/pull/27) rules out |
| `domain::owner::Host`, `domain/plugin.rs`'s replaced marketplaces, `cli/sessions/json.rs` | A second client type, aliases and Python's JSON interface |
| The `sessions` subcommands only Python called | The launchers call the domain directly. `tj sessions` keeps what a person reads. |

## 3. Decisions

| # | Decision | State | Options and why |
| --- | --- | --- | --- |
| R1 | Build on the `rust-only` branch, one pull request per stage, and merge it into `main` once | Decided | **Stages straight to `main`:** rejected. Self-update ships `main` to your installed `tj`, so a half-built switch would reach you mid-build. **One giant pull request:** rejected, because no review can cover 15,000 changed lines in one pass. Given up: the final merge's review covers a large range ([risk 5](#4-what-could-go-wrong)). |
| R2 | A new database file, not the same file with a version check | Decided | **Same file (core §2.5):** rejected. Every development run would replace your live database. A new file isolates them by construction, and rollback keeps the old one intact. |
| R3 | The client is read once in `main` and routed through one `Screen` port | Decided | **Each command reads the environment:** rejected. That is how `tj workflow` ignored the resolver. **Flags per command:** rejected by goal 5. |
| R4 | Claude's own plugin copies are switched off with `--settings` | Decided, pending the stage 3 spike | **Removing Claude's install records:** rejected, because TJ would be writing Claude's registry, which core §5.1 rules out. **Refusing while records exist:** the fallback if the spike fails, put to you then. |
| R5 | TJ's tools through `rmcp` | Decided | **Hand-written JSON-RPC:** rejected. MCP's handshake and schema change between versions, and `rmcp` is the official SDK. |
| R6 | Self-update builds with `cargo install` | Decided | **Release binaries from CI:** faster updates, but they need a publishing workflow and signing. Left for after the switch ([question 2](#9-open-questions)). |
| R7 | The crate becomes `tj` and moves to the repository root in the switch's pull request | Decided, as core §2.1 says | **Moving it in stage 1:** rejected, because every parallel stage would conflict on every path. |
| R8 | `ureq` stays for the downloads | Decided | **`reqwest` now (step 2h):** nothing here needs asynchronous HTTP, and the switch would add a stage of its own |
| R9 | A review's lane comes from its subject, by fixed rules | Decided by Tommy, 4 Dec 2026 | **A flag:** rejected for D6's reason. **One fixed lane, L4 (D6):** rejected, because a typo and a change to the Rust core got the same review. **The lane from a design's Level row:** rejected, because it means parsing prose, and a design is L1 whatever its level. |
| R10 | Review settings nest in one `[review]` table. `merge` and `items` stay where they are. | Decided | **Nesting everything now:** would change all 19 repositories' files, and change them again once a configuration convention exists ([question 3](#9-open-questions)) |

## 4. What could go wrong

| # | Risk | What is done |
| --- | --- | --- |
| 1 | Sessions still running at the switch lose TJ's tools, because Python's MCP server goes with the package | The switch runs once you've closed your sessions. The agent that merges it installs the Rust `tj`, starts one Claude and one Codex session to prove them, and reopens yours with `tj recover`, which reads the clients' own history. |
| 2 | TJ's records are lost: items, ownership and pull-request waits | Accepted in the requirements. Before the switch, the agent lists every open wait and owned item from the old database into the pull request, and registers the waits again afterwards. |
| 3 | Claude ignores `--settings` for `enabledPlugins`, so a stale copy still loads | Stage 3 starts with a native spike on Claude 2.1.336, and #331's case is its acceptance test. If it fails, the fallback in R4 is put to you before stage 3 goes on. |
| 4 | Parallel stages conflict | Each stage owns named modules (§6), and the baseline migration lists every table up front, so later stages only use it |
| 5 | The final pull request's `tj review` covers the whole branch | Each stage was reviewed in depth. If the final review can't finish on that range, it's put to you as the gate's owner, never bypassed. |
| 6 | Another session merges to `main` during the freeze | A freeze comment is on every open code pull request, and the sessions were told. The final merge is checked against `main`'s head. |
| 7 | `~/.cargo/bin` isn't on `PATH`, or `uv`'s old `tj` comes first | The switch's agent removes the `uv` install and checks `command -v tj` in a fresh shell |
| 8 | A cold `cargo install` takes minutes | Cargo's build folder is kept under `~/.cache/tjentic/target`, so an update rebuilds only what changed, about as long as `uv` took to build the same Rust |

## 5. Tests

| Done when | Acceptance case | Tier |
| --- | --- | --- |
| 1 | In CI on Ubuntu and Windows, a fresh clone with clean profiles and no Python or `uv` runs `cargo install --path .`, then starts `tj claude` and `tj codex` under `tmux` with throwaway profiles. Both list the repository's selected plugins at their pinned commits. | CI, native |
| 2 | The routing cases from PR #11 pass. A handoff from a Claude session opens a Codex recipient on the lane's model, and the reverse. | Integration, native |
| 3 | No `tj-listener`, `src/tjentic`, `pyproject.toml` or `*.py` file is left. A CI check searches the source for Python mentions outside the `python` plugin's name. | CI |
| 4 | A state folder holding `workflows.sqlite3` ends up with `workflows.sqlite3.bak` and a `tj.sqlite3` whose tables are exactly the baseline's | Integration, real SQLite |
| 5 | Claude's `installed_plugins.json` has a stale first record for a deleted worktree. `tj claude` still loads the pinned revision. A revision changed on disk refuses the start, naming the plugin. | Native, and integration |
| 6 | A pull-request event reaches a Codex session and a Claude session on a machine with no Python | Native |
| 7 | Every removed flag is rejected by `clap` as unknown | Integration |
| 8 | Each shim in §2.9 is listed in the switch's pull request with the commit that removed it | Review |
| 9 | Each command except `claude` and `codex` runs with `TJ_HOST=claude` and with `TJ_HOST=codex` and does the same thing on each | Integration, one test per command over both clients |
| 10 | Pull requests changing only `designs/`, a `critical` path, other code, only `.md` files, and a mix, get L1, L2, L4, L4 and the highest of the mix. Each comment names the subject and lane. The old keys are refused. | Unit for `Subject::lane` and classification, integration for the settings and the comment |

Plus step 2g's and step 2h's own cases, as the core design lists them, except the HTTP swap.

## 6. Delivery

Each stage is a pull request into `rust-only`. It links a sub-issue of #330, passes CI and a clean `tj review`, and its agent merges it. The lanes are proposed. Each delegation runs `agent:lanes` first.

| Stage | Builds | Owns | After | Lane | Estimate |
| --- | --- | --- | --- | --- | --- |
| 0 | This design, the `rust-only` branch, and a ruleset on it requiring the same checks as `main` | `designs/` | — | — | done with this pull request |
| 1 | The store (2.7) | `sqlite`, `migrations/` | 0 | L3 | 4 h |
| 2 | The command module and the resolver (2.1, 2.2), the removed flags and the shims (2.9) | `main.rs`, `cli`, `domain::client` | 1 | L3 | 4 h |
| 3 | Plugins at their pins (2.4), starting with the R4 spike | `revisions`, `marketplace`, `domain::plugin` | 1 | L4: step 2h decides its shapes | 5 h |
| 4 | `tj claude`, `tj codex` and `tj mcp`, with step 2g | `claude`, `codex`, `mcp`, `processes`, `domain::session` | 2, 3 | L3 | 5 h |
| 5 | Handoff, notices and review routing (2.5) | `terminal`, `domain::item`, `hosts` → `claude` and `codex` | 4 | L3 | 5 h |
| 6 | Install and self-update (2.6) | `update` | 1 | L4 | 3 h |
| 8 | Review lanes (2.8) | `domain::lane`, `domain::review`, `project::review`, `cli/review.rs`, `.tjentic/config.toml` | 2 | L4: this design decides each shape and place | 3 h |
| 7 | The switch: delete Python, rename and move the crate, CI, docs, `AGENTS.md`, the plan's checkpoint, and the merge to `main` | everything left | all | L4 | 3 h |

Stages 2, 3 and 6 run at the same time, and 8 alongside 3 and 4. The critical path is 1, then 3, 4, 5 and 7: about 22 hours. With three sessions at once that's about a day end to end.

## 7. Running it

- **Before the switch:** `main` stays frozen, and your installed Python `tj` keeps working. Every development run uses scratch folders for `XDG_STATE_HOME`, `CLAUDE_CONFIG_DIR` and `CODEX_HOME`, as `AGENTS.md` says.
- **At the switch:**
  1. You close your sessions.
  2. The agent merges `rust-only` into `main`.
  3. The agent runs `uv tool uninstall tjentic` and the install in 2.6.
  4. The agent starts one Claude and one Codex session to check them.
  5. The agent reopens your sessions with `tj recover`.
- **Rollback:**
  1. `git revert` the merge on `main`.
  2. `cargo uninstall tj`.
  3. `uv tool install git+https://github.com/tjentic/tjentic.git@<the commit before the switch>`.
  4. Rename `workflows.sqlite3.bak` back.

  Python's database was never opened, so it is as it was.

## 8. Checklist answers

**`rust:design-checklist`**
- **Crates:** one package, `tj`, as core §2.1 says. No reason to split it has come up.
- **Modules:** these are core §2.2's modules, and this design adds or changes:
  - `claude` and `codex`, each a `Screen` adapter;
  - `mcp`, TJ's tools on `rmcp`;
  - `terminal`, Kitty tabs;
  - `revisions`, step 2h;
  - `update`, which checks the install and rebuilds it;
  - `domain::review::Subject`, what a pull request changes.

  `hosts` is split between `claude` and `codex`, and goes.
- **Visibility:** an item is `pub` only when `main.rs`, `cli` or `tests/it` use it, as core §2.2 says.
- **Wiring:** `main` reads the arguments, the environment (into `Caller` and the folders) and the clock. It builds the store, the two `Screen` adapters, `revisions` and `terminal`, and passes them to the services.
- **Names:**
  - `Caller` is who runs a command.
  - `Screen` is a client's own screen, the name core §3.1's column uses.
  - `Folders` is TJ's state and settings folders plus the two client profiles.
- **Values:** `Subject` is a closed enum, and `lane()` is a method on it, so no caller maps subjects to lanes itself. `Caller` is valid by construction. Its constructor fails with `CallerError::BothClients`. `Pin`, `Revision` and `Generation` are as step 2h has them.
- **Entities:** `Transfer` has a `TypedUuid<Transfer>`, assigned before it is stored. `Launch` keeps its existing ID.
- **Aggregates:** `Item` is the root over its owner and its transfers. Accepting, cancelling and retrying are methods on `Item`, which keeps "one owner" true.
- **State:** a transfer is `Offered`, then either `Accepted` or `Cancelled`, and `accept` returns `Result<_, TransferError>`.
- **Behaviour:** routing by client belongs to `Screen` implementations, and the pin comparison to `plugin::Selection`. Nothing stays a free function.
- **Events:** no new ones. Delivery stays a row with receipts (core §2.5).
- **Ports:**
  - `Screen`, two real adapters;
  - `plugin::ports::Feed`, core;
  - `plugin::ports::Revisions`, one real adapter at an external boundary, which tests run against a local HTTP server, not a mock.

  The clock is read in `main`.
- **Wire and row types:** each table has its row types in `sqlite`. `claude` builds the `--mcp-config` and `--settings` JSON with `serde_json`, and `codex` builds the `-c` values. No domain type derives serde.
- **Storage:** Diesel, as `diesel:persistence` and `diesel:migrations` say. Recording a launch, writing `loaded` rows and each transfer change are each one immediate transaction. Failures map to not found, conflict and unavailable, and the migrator retries when two processes start at once, as core §2.5 says.
- **Error enums:**
  - `LaunchError`: `PinMismatch { plugin, pinned, found }`, `ClientMissing`, `Marketplace`, `Store`;
  - `CallerError`;
  - `HandoffError`;
  - `UpdateError`, keeping self-update's outcomes;
  - `OpenError`: `NewerSchema`, `Unavailable`;
  - `ProceduresError` gains `OldKey { key }`, for the old top-level keys.

  A lower error is the source of the variant that names what failed.
- **Panics:** none new.
- **Crates compared,** on crates.io on 4 Dec 2026:

  | Crate | Version | Updated | Dependents | Use |
  | --- | --- | --- | --- | --- |
  | `rmcp` | 3.12.1 | 2 Dec | 2,723 | TJ's tools. The official SDK; the alternative is hand-written. |
  | `diesel_migrations` | 2.4.0 | 13 Nov | 206 | The migrator, Diesel's own, as the convention names |
  | `tar` | 0.4.46 | 18 May | 4,047 | Unpacking tarballs |
  | `flate2` | 1.1.11 | 6 Nov | 9,449 | Decompressing them |
  | `which` | 8.0.6 | 26 Aug | 2,388 | Finding `claude` and `codex`, including `PATHEXT` on Windows |

  Nothing is pinned to an unreleased commit.
- **Tests:** as in §5. Unit tests sit beside the code. Integration tests are in `tests/it`, with a module per area. The store's tests use real SQLite, and the native tests use the pinned clients.
- **Toolchain:** the package is renamed and moved in stage 7. The edition, toolchain pin and `rust-version` are unchanged. The CI gate loses its Python jobs. No `unsafe`.

**`python:design-checklist`:** doesn't apply, because the change deletes the Python.

## 9. Open questions

| # | Question | Owner |
| --- | --- | --- |
| 1 | Does Claude 2.1.336 let `--settings` turn off `enabledPlugins` that the project's settings turn on, so only TJ's `--plugin-dir` copies load? | Stage 3's spike. Tommy chooses the fallback if it fails. |
| 2 | Release binaries from CI, for updates in seconds instead of a rebuild | Tommy, after the switch |
| 3 | A configuration convention: how settings nest, which file holds what, and defaults. It then decides `merge` and `items`. | Tommy, in dev-standards |

## 10. Change log

- 4 Dec 2026: proposed.
- 4 Dec 2026: review lanes by kind and the nested `[review]` table added, at Tommy's request (2.8, R9, R10, stage 8).

Not verified: open question 1; that Codex's terminal enables `<plugin>@tj` through `-c` the way core §3.2 found for threads; how long `cargo install` takes on Windows. Code read at `f2ac792` on 4 Dec 2026.
