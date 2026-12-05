# Design: one `tj`, in Rust, with no Python

| Fact | Value |
| --- | --- |
| Status | Accepted by Tommy, 4 Dec 2026 |
| Level | Full, confirmed by Tommy on 4 Dec 2026 |
| Requirements | [requirements.md](requirements.md), accepted by Tommy on 4 Dec 2026, with R13's change accepted the same day |
| Item | [#330](https://github.com/tjentic/tjentic/issues/330), with [#331](https://github.com/tjentic/tjentic/issues/331) |
| Follows | [Core design](../core.md): §2.1 layout, §2.2 modules, §3.1's `Driver` and its "Claude's own screen" column, step 2g and step 2h |
| Departs from | Core [delivery](#6-delivery)'s build order and "Running the Rust sessions before cutover", §2.5's "Who migrates", step 8's migrations case and the build order's dependencies; step 2b's refusal of other marketplaces (R16); §3.2's and step 2h's `plugins/cache/tj/` path, which gains the state folder's key, with step 2h's "Staged outside the plugin" case; the [self-update design](../self-update.md)'s D5, D8 and D11, uv and the Python launcher; the [review gate](../review-gate/design.md)'s §2.2, where the calling client reviews, D6, one lane for every review, and §2.3 and D11, the `review` and `review-documents` keys, with its requirement 2. Each page carries a note marking it. |
| Code read | `main` at `f2ac792`, 4 Dec 2026 |

### In 30 seconds

- **One branch, fourteen stages, one merge.** The branch `rust-only` deletes the Python in its first stage. Every later stage builds Rust on its own, as a pull request into the branch with its own review. `main` takes the whole branch once. `main` is frozen until then, so your installed `tj` doesn't change while it's built.
- **Rust has its own database and folders.** It never opens Python's. Your Python data stays where it is, untouched, for a rollback.
- **Every command starts the same way.** `main` works out once which client and conversation is calling. The command then runs that client's side through core's `Driver` port. Every session loads exactly the pinned plugins, from TJ's own copies, or refuses to start and names the plugin.
- **A review's lane comes from what the pull request changes.** The agent being reviewed can't choose it.
- **The installers and self-update use `cargo`.**

## 1. Boundary

**Inside:**
- **Every command:** `claude`, `codex`, `handoff`, `recover`, `sessions`, `item`, `review`, `report`, `lanes`, `selection`, `watch` (the monitor's events), the self-update, and the hidden `runtime` and `mcp`.
- **The rest of the build:**
  - the store;
  - plugin copies and the pin check (step 2h and #331);
  - process groups and the terminal's foreground (step 2g);
  - review lanes by kind;
  - `install.sh` and `install.ps1`;
  - CI, and the native and ruleset checks rewritten without Python.
- **What gets deleted:** `src/tjentic`, every Python test and script, `pyproject.toml`, `uv.lock`, `MANIFEST.in`, `.python-version`, the `python3` step in `require-item.yml`, and the name `tj-listener`.

**Outside:**
- **Core steps 3 to 7 and 9.** The launchers here implement `Driver`'s start and deliver operations for each client's own screen. The later steps add the rest of `Driver`.
- **Items with their own designs:** the task loop ([#334](https://github.com/tjentic/tjentic/issues/334)), `tj status` (#318), the dashboard (#319) and #151's session lifecycle, whose build follows these stages.
- **Step 2h's switch to `reqwest`** ([R8](#3-decisions)).
- **A Codex reviewer.** Codex stays refused until it can be confined to the checkout, which is a separate item.

**Talks to:**
- Claude Code and Codex, at `clients.toml`'s versions;
- GitHub: the marketplace, tarballs, `git ls-remote` and your `gh` token;
- Kitty;
- the clients' history folders.

---

## 2. Plan: how TJ works once built

This section states the routes decided and what each part guarantees. Each stage's pull request designs its own mechanism within those guarantees, writes it into this section, and is reviewed against them ([R15](#3-decisions)).

### 2.1 One entry: who is calling

- **`main.rs` builds a `Caller` once.** It holds the client, the conversation ID and the current folder's worktree.
- **The client comes from the client's own marker:** `CLAUDE_CODE_SESSION_ID` or `CLAUDECODE=1` for Claude, `CODEX_THREAD_ID` for Codex.
  - TJ removes a parent session's markers from every client it starts, so a TJ session carries only its own. Both markers mean a client was started inside another without TJ, and `Caller` fails, naming both, rather than guess.
  - TJ sets no `TJ_*` variable in a client, as the vision says. Python's `TJ_HOST` goes.
- **Outside a session, a `Caller` has no client.** Only `--host` names one from a plain shell, as `handoff` and `review` take it today.
- **`main` resolves the folders from the environment it reads.** Not with `dirs`, which core §2.6 rejected because on Windows it ignores `APPDATA` and has no state folder, so scratch profiles couldn't redirect it:
  - state: `$XDG_STATE_HOME/tjentic` or `~/.local/state/tjentic`, and `%LOCALAPPDATA%\tjentic` on Windows;
  - settings: `$XDG_CONFIG_HOME/tjentic` or `~/.config/tjentic`, and `%APPDATA%\tjentic` on Windows;
  - cache, written `<cache>` below: `$XDG_CACHE_HOME/tjentic` or `~/.cache/tjentic`, and `%LOCALAPPDATA%\tjentic\cache` on Windows;
  - client profiles: `CLAUDE_CONFIG_DIR` or `~/.claude`, and `CODEX_HOME` or `~/.codex`.

  On a fresh machine, Python's default state folder is also `tjentic`. Rust uses only its own file names there, never `workflows.sqlite3`, and never reads the old `tjterm` folders.
- **Settings follow the configuration convention** ([R10](#3-decisions)): TJ's own settings files and each repository's `.tjentic/` files.
- **`cli` is the command module.** It turns arguments into one domain call and prints the result one way:
  - tables, and `--json` where a command offers it;
  - errors as `tj: <message>`, followed by each source.
- **Exit codes:** a command keeps its documented codes. `tj review` keeps 0, 1 for a blocking finding, and 2 when it didn't finish, as the review gate decided. `tj claude`, `tj codex` and `tj recover <id>` pass through the client's own exit code, or 128 plus the signal that ended it, as today. Every other command uses 0, or 1 when it fails, and `clap` exits 2 on a usage error.
- **Commands keep their documented forms,** except resume. **`tj recover <session id or name>` is the one way to resume,** as [#151's L13](https://github.com/tjentic/tjentic/pull/151) decided ([R17](#3-decisions)): it finds the session's client and recorded folder itself. Every `--resume` flag goes, on `tj claude`, `tj codex` and `tj recover`.

### 2.2 One port, two clients

- **`domain::client::Client` is the only client type.** `domain::owner::Host` goes.
- **The session service drives a client through core's `Driver` port.** This change gives `Driver` two operations, each with a reason:
  - **`start`:** the client's own screen, with its arguments, environment, plugins and TJ's tools;
  - **`deliver`:** a notice.

  `claude::Driver` and `codex::Driver` implement them. Core steps 3 and 6 add the other operations to the same port, so nothing here is thrown away later.
- **A command means the same from either client.** `tj review`'s reviewer is Claude from a Claude session, a Codex session or a shell, until Codex can be confined ([#337](https://github.com/tjentic/tjentic/issues/337)). A shell still names `--host`, as the review gate's D5 decided, and `--host codex` is refused, as today.

### 2.3 Starting a session

`tj claude` and `tj codex` each guarantee, in this order:

1. **The build is current** ([install and self-update](#27-install-and-self-update)).
2. **The runtime runs** (step 2f's `ensure`).
3. **The plugins are the pins.** TJ reads the project's selection (step 2b), plus `design`, which the vision requires in every session, and the marketplace's default-branch commit, or the last one read when GitHub can't be reached. Every folder the client will load holds exactly the pinned commit's content: nothing the client would load, such as a skill, hook, agent, command or setting, is changed, missing or added. A folder that fails is replaced from the pin once. A second failure, or a failed download, refuses the start. The refusal names the plugin, the pinned commit and what was found, and is recorded as a `Report`.
4. **The launch is recorded, and the client starts** in the foreground in its own process group (step 2g), with no parent session's markers in its environment. It starts in the folder `tj` was started from, or on resume in the session's recorded folder, as `docs/sessions/README.md` promises. A resume is refused, saying why, when another live terminal or process holds the session or its recorded folder is gone.

| Part | Claude | Codex |
| --- | --- | --- |
| Conversation | `--session-id <id>` or `--resume <id>`, with `--system-prompt-snapshot off` | `--no-daemon`, `--cd` with the folder from step 4, and `resume <id>` when resuming. A new thread has no ID before launch. It is bound to its launch exactly, through a launch label in its instructions and its rollout, and never to a subagent's thread. A launch that can't be bound records a `Report`. |
| TJ's instructions and conventions | `--append-system-prompt-file`, so no command-line limit applies, and `--disallowedTools` as today | `developer_instructions`, appended to the user's own, on a new thread and on resume. Codex applies text given on resume only after the thread's next compaction (core §3.2's measurement). Until then a resumed thread keeps its first conventions, and the plan records the gap. A text too long for the command line goes through a file if Codex has a route. Otherwise the start is refused with a `Report` ([question 4](#9-open-questions)). |
| Plugins | `--plugin-dir` on each pinned revision. Claude's own copies of selected `@tjentic` plugins are turned off ([R4](#3-decisions)). | TJ's own copies ([plugins at their pins](#24-plugins-at-their-pins)), enabled with inline-table `-c` settings, as Python does, because Codex splits a `-c` key on every dot. Every other copy of each is disabled. In a folder Codex doesn't trust, TJ asks the trust question first and remembers the answer ([R14](#3-decisions)). TJ trusts the hooks of the plugins it loaded at their pins, so Codex never asks about them. Hooks from anywhere else stay Codex's choice. |
| TJ's tools | `--mcp-config` naming `tj mcp` | `-c mcp_servers.tj.…` as dotted keys, as Python passes them, so the user's own servers stay. `tj mcp` gets the environment it needs to find the same folders, profiles and tokens as the session: Python's list, plus `CODEX_HOME`, `CLAUDE_CONFIG_DIR` and the state and cache folders' variables. It keeps Python's 300-second tool timeout. |
| Notices | TJ's monitor plugin, which runs `tj watch`, written per build of TJ, so an update never leaves it stale | 2.6 |
| Model and effort | A handoff's lane through `domain::lane`. Otherwise the client's own default. | The same. The lane's family becomes Codex's newest model with that name ([R12](#3-decisions)). |

**Conventions:** TJ composes the selected conventions from the pinned revisions with step 2c's `domain::standards`, because a client lists only a skill's name and description. That meets core step 8's "Standards discovery" case on the first request. None of the marketplace's plugins has a `SessionStart` hook on 4 Dec 2026, checked in Claude's plugin cache, so TJ's instructions are the conventions' only route, and each reaches a session once. Stage 5a updates `docs/project-standards/README.md`, which still describes publishers' hooks.

**Permissions:** each client's own permission settings, such as your bypass mode, carry over unchanged, because `--settings` adds a layer and `-c` overrides only the keys it names.

**Plugins enabled at the user level:** a `@tjentic` plugin is turned off unless the project selects it or TJ requires it, as it requires `design`, because a selection lives in the repository. Plugins from the replaced marketplaces, `tjentic-project`, `tjentic-rust`, `tjentic-python` and `tjentic-learning`, are left out of selections and their installed copies turned off, as `Marketplace::REPLACED` does today. Plugins from other marketplaces load as each client decides today, A plugin from another marketplace that a repository's settings enable is left out of TJ's selection and named, as a replaced one is, so the repository still launches ([R16](#3-decisions)), and `tj review` names it as not reviewed against, as today. Whether a TJ session should turn them off is the vision's open question, which is yours, and the switch doesn't change it.

### 2.4 Plugins at their pins

This is core step 2h, without the `reqwest` switch. It guarantees:
- each pinned revision is downloaded once and unpacked so that no reader sees a half-written folder;
- only the runtime writes plugin folders, and a folder that a session or a review still uses is never deleted or changed. A damaged folder is replaced by a new one, while the old one stays for its users;
- what each folder should hold is recorded for as long as the folder exists, so a check after a reset or a crash can tell. A folder TJ can't vouch for is deleted and fetched again;
- state folders that share one `CODEX_HOME` never share or delete each other's Codex copies. So their copies sit under a name that carries step 2f's key for the state folder, not core's `plugins/cache/tj/`;
- TJ never writes Claude's `installed_plugins.json` or Codex's `config.toml`, so a stale record in either can't decide what a TJ session loads.

### 2.5 Handoff

- **`tj handoff` keeps every behaviour in the [workflows topic page](../../docs/workflows/README.md#hand-off-a-task)** and passes the routing cases from [PR #11](https://github.com/tjentic/tjentic/pull/11).
- **The recipient runs on the sender's client, as today:** a handoff from Claude opens Claude, and one from Codex opens Codex. Both clients can hand off. Choosing the other client would be a new feature, outside the requirements.
- **`tj workflow status ITEM` becomes `tj item status ITEM`.** It shows the item's owner, each transfer with its recipient and lane, the pull-request waits and each notice's receipts, as the workflows page describes. `hold` and `release` pause a workflow run between foreground runs, so they leave with `tj workflow` for #334, and a notice no longer checks a hold.
- **`tj recover <session id or name>` reopens a session** through its recorded client's `Driver`, in its recorded folder.
- **The recipient opens in a Kitty tab through the `terminal` adapter**, on the lane's model and effort.
- **Ownership and transfers are Rust tables, and their rules live in `domain::item`.** The `pr_eligible` view becomes a domain query with unit tests.

### 2.6 Notices

- **A pull-request notice is a `message` row with receipts,** as core §2.5 says. `domain::delivery` folds into `domain::message`, which the audit found as a second copy.
- **A notice reaches a connected session** without waiting for it to reconnect, for both clients.
- **A delivery records its claim before it contacts the client.** An outcome TJ can't confirm is kept as uncertain, shown by `tj item status`, and never resent blindly, as the workflows page says today.
- **Claude:** the monitor plugin's `tj watch` shows the notice.
- **Codex:** before any wake, TJ checks the thread with its own code: that it exists, that it is in the item's worktree, and that the pins match, by the same check as at launch. Which process runs the woken turn, with which plugins, is decided by a spike in stage 6b ([question 2](#9-open-questions)). The options are:
  - Codex's shared daemon, started with TJ's selection;
  - an app-server TJ starts for that wake;
  - holding the notice for the session's next turn, with no wake.

  An open session and a closed one differ, because Codex lets only one process write a thread: while the terminal is open, no other app-server can resume it. The spike covers both cases and keeps today's behaviour for each. A wake never runs on plugins TJ didn't choose. Holding a notice for a closed session drops today's wake, so that choice goes to Tommy, not the spike.

### 2.7 Install and self-update

- **The installers,** `install.sh` and `install.ps1`, leave one `tj` on `PATH`. It is built from the chosen source: `main` by default, or a checkout's path or a commit, as CI uses. They guarantee:
  - the build uses the source's pinned toolchain when rustup is there, or any `cargo` at or above `rust-version`, and installs rustup's minimal profile when there is none;
  - the build uses `--locked`, so it gets exactly the dependencies CI tested;
  - `tj --version` names the commit it was built from, so the switch and the update can check it;
  - the build and the C compiler's temporary files stay out of a small `/tmp`, under `<cache>/build/`, as self-update's D5 has them;
  - on Windows, missing MSVC build tools stop the install, with the command that installs them;
  - `$CARGO_HOME/bin` is on `PATH`, and any uv-installed Python `tj` is uninstalled once the new one is checked, wherever it sits on `PATH`.
- **The update check gates the commands it gates today** in Python's `_checks_first`: `tj claude` and `tj codex` (stages 5a and 5b), `tj recover <id>` and `tj handoff` with a task, `--retry` or `--to` (stage 6a), and `tj review` (stage 9).
- **The update keeps the [self-update design](../self-update.md)'s behaviour:**
  - only an install that follows a branch is compared with that branch and rebuilt, with the toolchain the target commit pins. An install from a folder or a commit starts with a notice (D3), and a checkout run in place starts as it is;
  - it refuses, saying why, when it can't check or update, and on Windows;
  - two `tj` never update at once: D8's guarantee stays, and only its lock's place, in uv's environment, is superseded;
  - a consistent copy of the store is kept before an update (D7).

**How stage 8 built it** ([#362](https://github.com/tjentic/tjentic/issues/362)):

- **The install record is Cargo's.** `cargo install` writes `.crates2.json` in its root, the folder above `bin`. `update::Install` reads the entry for package `tj` whose `bins` hold the running program's name. Cargo 1.100 records a branch install as `tj 0.1.0 (git+<url>?branch=main#<commit>)`, probed here, so the source ID says the kind, as `direct_url.json` did for D3:

  | Source ID | `update::Origin` | The check |
  | --- | --- | --- |
  | `git+<url>?branch=<name>#<commit>`, `?tag=<name>`, or no query for the default branch | `Tracking` | Compares and updates |
  | `git+<url>?rev=<rev>#<commit>` | `Pinned` | Starts, with a notice |
  | `path+…` or any other | `Untracked` | Starts, with a notice naming it |
  | No record lists the program, or it isn't in a `bin` folder | `InPlace` | Starts, silently |

  `InPlace` is a build run where Cargo built it, such as `cargo run` and the tests, so D3's notice for "no record" goes: a Rust build can't tell a copied program from a checkout's.
- **`tj --version` prints `tj 0.1.0 <commit>`.** `build.rs` runs `git rev-parse HEAD` in the package's folder and reruns when `HEAD` or its branch moves. Cargo's checkout of a Git source keeps its `.git`, probed on 1.100, so a Git install knows its commit too. A source with no `.git` prints `(commit unknown)`. The installers and the update share one target folder, and there, in CI's install job, Cargo didn't run `build.rs` again for the checkout of a new, empty commit, so the program kept the previous commit. They set `TJ_EXPECTED_COMMIT` to the commit they expect, which `build.rs` declares with `rerun-if-env-changed`, and the commit is still read from Git.
- **The check, `update::Check::require_current`,** keeps self-update's steps, in this order:
  1. Read the record in the folder above the program's `bin`, following a link to the program first. `InPlace`, `Pinned` and `Untracked` go on, as the table says.
  2. Run `git ls-remote` at the recorded URL for the branch's or tag's full name, or `HEAD`, from `<cache>`, with D2's exact matching, a tag read through its `^{}` line, `GIT_TERMINAL_PROMPT=0`, SSH in batch mode unless you set an SSH command, and a 30-second limit. A missing branch or an unreachable source refuses.
  3. The same commit goes on, if this program names it too; one that doesn't, such as a build step 9 rejected, which the record already names, refuses, with the `cargo install --force` that builds it again, since without `--force` Cargo sees nothing new.
  4. On Windows, refuse with the `cargo install` command to run once every `tj` is closed (D10), through `rustup run <channel>` when rustup is there to read the toolchain the source pins, since only rustup's own `cargo` reads `+<channel>` and another may come first on `PATH`, and quoted for PowerShell and `cmd.exe`.
  5. Take `.tj-update.lock` in the install root, beside Cargo's record, waiting and saying so while another `tj` holds it. Then read the record again: a different commit means another `tj` installed it, so this one starts it without building (D8).
  6. Copy the store: `Store::keep_before_update` takes the store's shared lock, opens the store read-write, so SQLite rolls back a write a stopped `tj` left in its journal, writes a `VACUUM INTO` snapshot to a staging file of its own, syncs it, checks its schema, and renames it to `store.sqlite3.<UTC time>.<12 digits of the commit>.bak`. The newest copy of each of the three builds copied last is kept, so an update tried again from one build replaces its own copy instead of pushing out older builds'. A reset's copies name their schema before the time, so pruning never matches them (D7).
  7. When `rustup` answers, fetch only the followed commit into `<cache>/build/source.git` and read its `rust-toolchain.toml`. `rustup toolchain install <channel> --profile minimal` provides it. Without rustup, the `cargo` on `PATH` builds, and fails below `rust-version`.
  8. Run `[rustup run <channel>] cargo install --locked --root <root> --git <url> [--branch <name> | --tag <name>] tj` from `<cache>/build`, with `CARGO_TARGET_DIR` and `TMPDIR` under it, without Git's repository variables, so a `tj` started from a Git hook builds a program naming its own commit, and the output in the terminal (D5). No `--force`: Cargo rebuilds when the branch's commit moved and otherwise changes nothing, which step 9 refuses. Ctrl-C reaches Cargo too, and the check says the update stopped; a build that finished anyway counts.
  9. The record must name a new commit, and the new program's `--version` must name it. Then the lock is released and the new build runs the command again with the same arguments, through `exec` on Unix (D9).
- **Refusals** print `tj: <error and its causes>`, then the advice. At a plain shell that is "Nothing started" and that the clients still run on their own, with how to pin this build after a failed build, through the toolchain it was built with (`TJ_TOOLCHAIN`, which `build.rs` reads from `rust-toolchain.toml`). Inside a session, which a client's marker shows until stage 3's `Caller` replaces it, the agent is told to report it and work round nothing.
- **The older runtime stops.** Cargo puts the new `bin/tj` in place by renaming it over the old one, probed here as a new inode. So the old build's runtime finds its program replaced when the new build's first `ensure` greets it, and retires (step 2f), and a reset no longer waits on it. Stage 5a's launch runs `ensure` straight after the check.
- **Wiring.** `cli::update::require_current(state, command, refused)` reads the program, the cache folder, the clock and the markers, and breaks with the exit code to end with. Stages 5a, 5b and 6a call it first in their commands. `tj review` already calls it, before anything else, and a refusal exits 2, a review that didn't finish.
- **The installers,** `install.sh` and `install.ps1`, take `--branch` (default `main`), `--commit` with all 40 digits, since Git fetches a commit only by its full ID, `--path` and `--repository`. They fetch only the commit to read its toolchain and `rust-version`, install rustup's minimal profile when neither rustup nor Cargo is there, run `cargo install --locked --force --root` with Cargo's root named, so Cargo's own `install.root` setting can't put it elsewhere, with the build under `<cache>/build/`, and check that `tj --version` names the commit: the fetched one, or for a branch the one Cargo recorded. Then they add Cargo's `bin` to `PATH` for new shells, as rustup does: `~/.profile`, `~/.bashrc`, `~/.bash_profile` and `~/.bash_login` where they exist, and zsh's `.zshenv` where zsh is installed, or the user's `Path` on Windows; uninstall a uv tool `tjentic`; and fail if another `tj` still comes first. `install.ps1` stops first without the MSVC build tools, naming the `winget` command, puts back the variables it set in the caller's PowerShell, and reads native commands' errors without Windows PowerShell 5.1 ending the script. A Windows install doesn't update itself, so you run `install.ps1` again.
- **CI's `install` job** runs each installer from a fresh clone of the pull request's head on Ubuntu and Windows, with a failing `python` and `python3` first on `PATH`, no `uv`, and empty profiles, then checks in a new shell that `tj --version` names the head. On Ubuntu it then installs from a local bare repository with `--branch`, moves that branch, and checks that `tj review` rebuilds the install with a real `cargo install` and restarts as the new commit. Starting `tj claude` and `tj codex` from it joins the job with stages 5a and 5b.
- **Tests.** `tests/it/update.rs` runs a copy of the built `tj` in a scratch install root whose record follows a local repository, with a stand-in `cargo` and `rustup` first on `PATH`, for self-update's cases that still apply: behind, current, offline, failed build, nothing new, the refusal in a session, the failed copy, two at once, the notices, an ungated command and Windows. `tests/it/store.rs` checks the copies against real `SQLite`. CI's `install` job runs it end to end with a real `cargo install`, a gate of `CI complete` since stage 7 ([CI](#212-ci)).

### 2.8 The store

- **Rust's database is `store.sqlite3` in TJ's state folder.** It is one baseline migration under `migrations/`, embedded with `diesel_migrations`.
- **While the schema is in development** (`personal:migrations`):
  - a database from a newer build is refused, naming its version;
  - an older one is reset, keeping a complete and consistent copy beside it, its journal included, and recording a `Report`;
  - a reset never happens while another TJ process has the store open, and no process ever writes to a file that was moved aside. Two processes opening at once take turns;
  - a reset never waits on a process you can't see. The new build stops an older runtime itself, so only sessions you can close remain.

  Tables that Tommy declares stable, as #151 proposes for the session tables, migrate forward instead.
- **An owner change moves its waits.** When an item changes owner, its undecided pull-request waits move to the new owner, as the `pr_owner_changed` trigger does today, whether stage 1 keeps a trigger or a domain rule.
- **The baseline's tables, each with typed columns:**
  - sessions: `sessions`, `launches`, `session_links`, `session_resumes`, `worktree_claims`, which stays as Rust has it until #151's later parts change it by migration;
  - items: `items`, with their titles; `item_requests`, `tracker_references`, `worktree_ids`;
  - handoff: `transfers`, `offers` (today's `terminal_offers`), `recipient_launches`, `lane_decisions`;
  - pull requests: `pr_waits`, `pr_decisions`;
  - messages: `messages`, `receipts`;
  - `reports`;
  - `trusted_folders`, each folder you trusted for Codex (R14);
  - step 2h's plugin records, which stage 4 names.

  `pr_eligible`, `pr_deliverable` and `pr_wait_snapshot` become domain queries. Handoff's crash-safe assignment and `--next` deliveries, today's `deliveries`, become `messages` with `receipts`, which `--retry` reads. Python's `checks` and `intakes` belong to the dropped `tj workflow`, and `offer_items` folds into `offers`.
- **Removed:**
  - the `include_str!` of Python's schema;
  - `is_python_only`;
  - `stored.rs`'s tolerance for rows Python wrote;
  - the placeholder `command` and `phase` values Rust wrote for Python.

**How stage 1 built it** ([#349](https://github.com/tjentic/tjentic/issues/349)):

- **Fit.** `sqlite::baseline` compares the versions in Diesel's `__diesel_schema_migrations` with the embedded ones, reading the record only if it exists, so the check never writes:
  - a newest applied version later than any embedded one is newer, and refused;
  - an applied version no embedded migration has is older, and so are tables with no record, which the reset copy names `unversioned`;
  - every embedded version applied is current; otherwise the store is behind, and the missing migrations apply on top, which is how a table Tommy declares stable will migrate forward.

  Changing the baseline means a new folder name under `migrations/`, so its version changes; an edited baseline under its old name isn't detected.
- **Taking turns.** Every opener holds `store.sqlite3.lock` beside the store, through the standard library's file locks (`flock` on Unix, `LockFileEx` on Windows), which the OS releases when a process dies:
  - shared for as long as its `Store` lives;
  - exclusively only while it builds or resets.

  An opener reads the fit under the shared lock. When the store needs building, it releases that and tries for the exclusive one every 50 ms, rechecking the fit each time, so of several openers one builds and the rest find it current. After 10 seconds, `SQLite`'s busy timeout, it fails with `InUse` and says to end the other TJ process.
- **The reset**, under the exclusive lock, never moves the store, so no process can write to a moved file:
  1. `VACUUM INTO` writes a complete, consistent copy, write-ahead log included, to a staging file, which is synced and checked for the version it was taken from.
  2. It's renamed to `store.sqlite3.<version>.<UTC time>.bak`.
  3. One immediate transaction drops every table and view, Diesel's record included, runs the baseline, and records a `Report` naming both versions and the copy.

  A failure before the copy is renamed leaves the store as it was.
- **Typed columns.** Every table is `STRICT`, so a row of the wrong type can't be stored and `stored.rs` goes. `pr_owner_changed` stays a trigger. `pr_wait_snapshot`, `pr_eligible` and `pr_deliverable` became Diesel queries in `sqlite::rows`.
- **Folded tables.**
  - `deliveries` became `messages` with `receipts`, whose state is claimed, uncertain or delivered, and `transfers.action_message`.
  - `item_titles` became `items.title`, and `items.state`, open or closed, replaced `phase`, `hold`, `command` and `directory`.
  - `offer_items` and `terminal_offers` became `offers`, one row per offered transfer, with `new_item`.
- **Not yet built.**
  - The baseline has no plugin records: stage 4 names them.
  - The new build doesn't yet stop an older runtime before a reset, because stage 1 has no launcher. An older runtime holds the store open, so the reset waits on it and fails with `InUse`. Stages 5a and 8 stop it: stage 8's update replaces the program, so the old runtime retires at the new build's first `ensure` ([install and self-update](#27-install-and-self-update)), which stage 5a's launch runs before it opens the store.
  - On Windows a runtime that `tj register`, `tj ensure` or `tj watch` starts inherits that `tj`'s output pipes, as Windows gives a new process every inheritable handle, so whatever reads their output to its end waits for the runtime, which lives while a wait remains. The removed launcher gave these commands files. Clearing the handles' inherit flag needs `unsafe`, which the Rust standards forbid in every crate, so stage 5a, the runtime's launcher, starts the runtime without them ([#391](https://github.com/tjentic/tjentic/issues/391)); until then a Windows caller gives these commands files, as the tests do.
  - The runtime's socket, lock and log, and the poller's lock, have names of their own, so a runtime of the build from `main`, which serves `workflows.sqlite3` in the same state folder, and this branch's never reach each other or wait on each other's locks.
  - `tj review` takes the pins from Claude's registered tjentic marketplace, refused unless it comes from tjentic/marketplace and its manifest is as committed, and accepts only the plugins the clone loads, its dependencies included, each a folder Claude's `installed_plugins.json` records at its pin, as the launcher's lookup did. It doesn't check that its files match the publisher's tree, as the launcher's `PackageTree.verify` did; stage 4's pinned revisions replace both.
  - A Codex wake is refused until stage 6b builds TJ's own check before it, because Python's check left with Python. Until then, a Codex review notice stays pending and the runtime's poller doesn't try to send it (`Queue::CHECKS_THREADS`), and the tests that send one are ignored with that reason. Stage 6b also brings back two cases whose tests went with Python's check: a notice whose wake fails to start is retried, and a refused check for one session doesn't hold back another's notice.

### 2.9 Review lanes

- **`domain::lane` is the one lane module.** It holds `Lane`, the `Ladder` and the fixed rules that give TJ's own work its lane. Python's `lanes.py` goes.
- **`domain::review::Subject` is what a pull request changes.** `Subject::lane()` is fixed, and a pull request takes the most capable lane of its subjects, L1 before L2 before L4:

  | Subject | Lane | From `agent:lanes` |
  | --- | --- | --- |
  | `Design` | L1 | An independent evaluation of a consequential design |
  | `CriticalCode` | L2 | High-stakes review |
  | `Code` | L4 | Ordinary review |
  | `Documents` | L4 | Ordinary review |

- **Each changed path gets a subject:** under `designs/` is `Design`; one of the `critical-paths` patterns is `CriticalCode`; `.md` is `Documents`; anything else is `Code`. The rules are read at the base branch's head.
- **The settings are one table**, and the old `review` and `review-documents` keys are refused with an error naming it:

  ```toml
  [review]
  code = "dev:review"
  documents = "documentation:review"
  critical-paths = ["src/**", "migrations/**"]
  ```

  This repository's file is the only one with the old keys, checked on 4 Dec 2026. It changes in stage 10, not stage 9, because until the switch every pull request is reviewed by the installed `tj review`, which reads the old keys. Each subject has its own procedure key: `code`, `critical`, `documents` and `design`. A missing `critical` uses `code`'s procedure, because critical code is code. Any other missing key gets TJ's default procedure, never another subject's, so a design is never reviewed as code. The final names and nesting follow the configuration convention (R10).
- **`design:review` would be a design-standards task skill.** Until it exists, this repository sets no `design` key, and designs get TJ's default procedure on L1.
- **Conventions and procedures come from the same revisions as a session's.** `tj review` reads the plugin selection as the review gate's requirement 2 and §2.3 say: the default branch's selection plus what the pull request's branch adds, so a pull request can't drop a plugin to escape its rules. It reads the procedure settings at the base head. It asks the runtime to make sure each pinned revision is on disk ([plugins at their pins](#24-plugins-at-their-pins)), keeps them from being deleted while it reads, and runs the launch's plugin check, refusing on a mismatch. This replaces `review --plugin`, through which Python passed its installs.
- **A mixed pull request:** the second pass follows each present subject's procedure, on that most capable lane.
- **The comment names the subject, lane, model and effort.**

### 2.10 What goes

| Removed | Why |
| --- | --- |
| `tj workflow`, with `hold` and `release` | Codex only, and redesigned for both clients in #334. Its `status` moves to `tj item status` ([handoff](#25-handoff)). |
| `tj plugins update`, `tj plugins check` | The launch check replaces them (core §3.4) |
| Every flag that names a folder, profile, interpreter, listener, marketplace or directory TJ can find itself: `--state`, `--config`, `--python`, `--claude-profile`, `--codex`, `--listener`, `--profile`, `selection --marketplace`, `selection --directory` and `item create --directory`, which run from that folder instead, `worktree --directory`, and `worktree` itself. `sessions --path` and `--cwd` stay: they name a session's folder, not TJ's own | `main` resolves them ([one entry: who is calling](#21-one-entry-who-is-calling)) |
| The `register` fingerprint, the wait for an older `serve`, the `ensure` fallback, `review --plugin`, the "older TJ" folders, `owner::Host`, `cli/sessions/json.rs`, and the `sessions` subcommands only Python called | Shims, aliases and Python's interface |

### 2.11 Native checks

- **The cases that need the real clients run in CI's native jobs,** on Linux and Windows, with the clients at `clients.toml`'s versions, named for `main`'s check names, Native standards delivery, Native session recovery and Native item creation, with each system's suffix, such as `(ubuntu-latest)`, since stage 7 removed the per-name jobs.
- **No Python runs in them.** They start each client in print mode against a loopback model, in a scratch profile, and read what the client sent.

**How stage 2a built it** ([#352](https://github.com/tjentic/tjentic/issues/352)):

- **Where.** The cases are `tests/it/native`, a module of the one integration binary, as `rust:testing` requires, rather than a `tests/native` binary of their own. A submodule per check: `delivery`, `recovery` and `items`. Each case is `#[ignore]`d with its reason, so a plain `cargo test` and the `checks` job skip it, and a native job runs one area: `cargo test --locked --test it -- --ignored native::<area>::`.
- **The harness**, beside the cases:
  - `client::Client` starts Claude with `-p`, `--output-format stream-json`, `--verbose` and `--allowedTools Bash`, and Codex with `exec --json` and `--dangerously-bypass-approvals-and-sandbox`, since a scratch user has no sandbox to give, and reads the conversation's ID from the first event. It refuses a client on `PATH` whose `--version` isn't the pin.
  - `model::Model` is an HTTP server on loopback. It records every request and answers Claude's Messages, streamed or not, and Codex's Responses. A case can script one shell call, through Claude's `Bash` or Codex's `exec_command`, and read its result from the next request. It reads only plain bodies: neither client compressed one on 5 Dec 2026, and a compressed one fails the case, naming it.
  - `profile::Profile` is a scratch user in one temporary folder: the home folder, every folder TJ resolves ([one entry](#21-one-entry-who-is-calling)) and both clients' profiles, with Codex's `config.toml` pointing at the model. Its commands drop inherited `ANTHROPIC_`, `CLAUDE`, `CODEX_`, `OPENAI_`, `TJ_`, `GIT_`, `GH_` and `AZURE_DEVOPS_` variables, `GITHUB_TOKEN` and `GITHUB_ENTERPRISE_TOKEN`, so no parent session's markers, Git hook's `GIT_DIR` or tracker credential reaches a case, and find this build's `tj` first on `PATH`. Each runs in a process group of its own, or a job on Windows, for at most two minutes, and whatever it leaves running is ended, so no process it started holds its output open.
- **The first cases** use only what stage 1 built. Later stages replace them with their own:
  - delivery: a client's first request carries the prompt and the project's `AGENTS.md` once. Stages 5a and 5b start the clients through their `Driver` and check the selected plugins at their pins, as [tests](#5-tests) case 1 says.
  - recovery: `tj recover --resolve` finds a conversation each client held by its ID, with its client and folder, and `tj recover --json` lists a Claude one from its project. A print-mode Codex thread isn't listed, because Codex's `thread/list` leaves `exec` threads out by default. Stage 6a reopens a session through its `Driver` and lists its interactive Codex threads.
  - items: the model asks the client's shell to run `tj item create`, which creates one issue in the `gh` stand-in, and the same request again returns the recorded item. Stage 5c calls TJ's `create_item` tool instead.
- **CI.** One composite action, `.github/actions/native-cases`, serves every native job:
  - it installs the pinned clients with `npm`, reading the versions from `clients.toml`. On Windows it puts the clients' own `.exe` programs on `PATH` rather than npm's `.cmd` shims, which Windows finds only through a shell. TJ's own lookup has the same limit ([#389](https://github.com/tjentic/tjentic/issues/389), stage 6);
  - it puts programs that fail first on `PATH` as `python`, `python3`, `py` and `uv`, and checks they come first. Each records its use, which fails the job even when the caller ignored the failure, as [tests](#5-tests) case 1 asks;
  - it runs the area and fails when no case ran, so an emptied area can't pass.

  The jobs are in `ci.yml`, one per area with a matrix over both systems, and stage 7's one required check, `CI complete`, needs them all ([CI](#212-ci)), in place of the three per-name jobs that passed only when both systems passed.

### 2.12 CI

- **One check is required.** Every gate of a pull request is a job of `ci.yml`, and one aggregate job is the only check of them a ruleset requires, as github-actions' `required-checks` rule says.
- **The files a pull request changes decide which gates it skips,** never a label or anything else an agent sets, so a change only to documents doesn't wait for the end-to-end jobs on both systems.
- **No check of TJ runs Python.** The docs check does until [question 5](#9-open-questions) is decided, and the workflow lint runs actionlint and zizmor through uv, as github-standards publishes it.

**How stage 7 built it** ([#361](https://github.com/tjentic/tjentic/issues/361)):

- **`CI complete`** is `ci.yml`'s aggregate job. It runs `if: always()`, needs every gate, and fails, with an `::error` naming each gate and its result, unless each succeeded or was skipped because `changes` said the change didn't need it. The gates are `changes`, `checks` on both systems, `workflows`, `item-cases`, the three native areas on both systems, and `install`, stage 8's update check, on both systems.
- **`changes`** skips gates only on a pull request into a branch whose ruleset requires checks, `main` or `rust-only`, since changing a pull request's base doesn't run CI again: a pull request into another branch could move to a protected one with a check that skipped gates for its old base. It lists the files between the head and its merge base with the base branch, without rename detection so a rename lists both paths, and outputs `false` for each native area and `install` only when every file is under `designs/`, `docs/` or `plans/`, or is `README.md` or `VISION.md`, which no build, test or installer reads. Any other file, an empty list or any other event runs every gate. `AGENTS.md` isn't skippable, because `checks` reads it. Moving a pull request from `rust-only` to `main` keeps a check that skipped gates for `rust-only`, which no stage does.
- **The rulesets.** `.github/rulesets/main.json` defines `main`'s ruleset in the form GitHub's ruleset API takes: a pull request, no force push or deletion, the Renovate app's bypass for pull requests, and three required checks, `CI complete`, `Item / Linked item` and `review`. The last two can't be gates: `Item` runs from the default branch under `pull_request_target`, and TJ sets `review`. The live ruleset still requires `main`'s old names, which `main`'s CI reports, and changes at the switch with `gh api -X PUT repos/tjentic/tjentic/rulesets/28365337 --input .github/rulesets/main.json`. `rust-only`'s ruleset needs no change: it requires `checks (ubuntu-latest)` and `checks (windows-latest)`, which `ci.yml` still names.
- **Rulesets hold** is `tests/it/rulesets`, run by the Rulesets workflow on every pull request, on pushes to `main` and `rust-only`, and daily. It keeps `scripts/verify_rulesets.py`'s rules for every public tjentic repository's default branch, reading them through `gh`, and adds one: the ruleset GitHub applies to the branch a run checks, a pull request's base or the pushed branch, must hold everything that branch's definition under `.github/rulesets/` says, where one exists. Arrays match in any order, and keys GitHub adds, such as a rule's defaults, are allowed. A pull request into `rust-only` has no definition to check. It is an ignored case in the integration tests, as the native cases are, because the design keeps one package (§8). It isn't a gate, because another repository's ruleset could fail it.
- **The item check,** `require-item.yml`, reads the `.tjentic/` files with taplo, a Rust TOML toolkit it downloads at a pinned version and digest, after refusing invalid UTF-8 and dropping a byte-order mark, and finds the description's issue links among the `<a>` tags of its HTML with `grep`, keeping each link's rules. No HTML parser runs on the runner without Python or another download, so the fixtures pin the forms GitHub renders: double-quoted attributes with `>` escaped, and links with and without `data-url`. taplo, not the runner's `yq`, because `yq` accepts a repeated key, which TJ's parser refuses, so the gate wouldn't fail closed. `.github/tests/require-item/run.sh` runs the install and the check, taken from the workflow, on fourteen cases with a `gh` stand-in, and `item-cases` runs it in CI.
- **`workflows`** calls github-standards' `check-workflows.yml` at a commit, since it has no release, which runs actionlint and zizmor's pedantic persona ([#412](https://github.com/tjentic/tjentic/issues/412)). zizmor's exceptions are in `.github/zizmor.yml` with their reasons, and on the native action's `npm install` step.
- **Case 3** of [tests](#5-tests) is `tests/it/python`: no Python file, packaging, tool versions or `scripts/` is tracked, and no line under `src/`, `tests/` or `.github/` installs or runs Python or uv, or names `tj-listener`, except the docs check's two lines.
- **`scripts/` is gone,** with the native harness stage 2a replaced, the ruleset scripts this stage replaced, and `verify_self_update.py`, which stage 8's `install` job replaced. `main` keeps them as a reference.
- **Not yet built.**
  - The docs check runs `check-docs` through uv in `checks` on Linux, until question 5 is decided. It stays in `checks`, because `rust-only`'s ruleset requires that job and not `CI complete`.
  - The workflow lint runs actionlint and zizmor through uv inside github-standards' reusable workflow, which publishes them that way.
  - Pushes to `main` and `rust-only` run in a concurrency group per branch and commit, so none cancels another, at the coordinating session's request, where `github-actions:reliability` groups by `github.ref`.

---

## 3. Decisions

| # | Decision | State | Options and why |
| --- | --- | --- | --- |
| R1 | Build on `rust-only`, one pull request per stage, then one merge into `main`: stage 10's pull request, from a branch built on `rust-only` | Decided | **Stages straight to `main`:** rejected, because self-update would ship a half-built switch to you. **One giant pull request:** rejected, because no review covers it in one pass. Given up: the final review's range is large ([risk 5](#4-what-could-go-wrong)). |
| R2 | A new database file and folders, never Python's | Decided | **The same file with a version check (core §2.5):** rejected. Development runs would replace your live data, and rollback would lose it. |
| R3 | The client is read once in `main` and routed through `Driver` | Decided | **Each command reads the environment:** that's how `tj workflow` ignored the resolver. **A separate `Screen` port:** rejected, because it would be scaffolding beside core's `Driver`. |
| R4 | Claude's own copies of selected plugins are turned off with `--settings`'s `enabledPlugins` | Pending the stage 4 spike on Claude 2.1.332 | **`--setting-sources user`:** also works, but drops the repository's own settings, such as its permissions. **Removing Claude's records:** rejected, because TJ would write Claude's registry. **Refusing while a stale record exists:** the fallback, put to you if the spike fails. |
| R5 | TJ's tools through `rmcp` | Decided | **Hand-written JSON-RPC:** rejected, because the official SDK tracks MCP's changes |
| R6 | `cargo install`, through the installers | Decided | **Release binaries from CI:** faster updates, but they need publishing and signing ([question 3](#9-open-questions)) |
| R7 | The crate becomes `tj` at the repository root in stage 1, before any parallel stage | Decided | **Moving it at the switch:** rejected, because every stage would build on paths that change at the end |
| R8 | `ureq` stays | Decided | **`reqwest` now:** nothing here needs asynchronous HTTP. It waits for step 4a. |
| R9 | A review's lane comes from its subject, by fixed rules | Decided by Tommy, 4 Dec 2026 | **A flag:** rejected for D6's reason. **L4 always:** a typo and a core change got the same review. **The design's Level row:** that means parsing prose. |
| R10 | Every TJ setting follows the configuration convention, [dev-standards#38](https://github.com/tjentic/dev-standards/issues/38), written before stages 3 and 9. Each repository's `.tjentic/` files change once, at the switch. | Decided by Tommy, 4 Dec 2026 | **Only `[review]` now, the rest later:** every repository's settings would change twice, and stages 3 and 9 would be reshaped. Given up: stages 3 and 9 wait for the convention. |
| R11 | The Python leaves the branch in stage 1. Stages read it on `main` as a reference. | Decided | **Delete it at the end:** every stage would have to keep it building and tested, which shapes the Rust around it, the exact failure this fixes |
| R12 | The `codex` adapter hand-writes wire types for the app-server calls Python makes today: `initialize`, `config/read`, `model/list`, `skills/list`, `hooks/list`, `plugin/installed`, `thread/list`, `thread/read`, `thread/turns/list`, `thread/start`, `thread/resume`, `thread/name/set`, `thread/inject_items` and `turn/start`, in `codex::wire` | Decided | **Generated types (core's `typify` question):** they belong with step 3's full protocol, which core leaves open. Given up: fourteen calls written by hand, replaced at step 3. |
| R14 | In a folder Codex doesn't trust, TJ asks the trust question and remembers the answer. TJ trusts the hooks of the plugins it loaded at their pins. | Decided by Tommy, 4 Dec 2026 | **Refuse the start:** rejected by Tommy. **Start without TJ's plugins, as Python does:** breaks goal 4. **Write Codex's `config.toml`:** TJ never writes a client's own settings. Given up: TJ keeps a trust record beside Codex's. |
| R17 | `tj recover <session id or name>` is the only way to resume, and every `--resume` flag goes | Decided by Tommy, as [#151's L13](https://github.com/tjentic/tjentic/pull/151) records | **Three routes, as today** (`tj claude --resume`, `tj codex --resume`, `tj recover --resume`): redundant, and two need you to know the client. Given up: the old flags, which are rejected. |
| R16 | A plugin from another marketplace that a repository's settings enable is left out of TJ's selection and named, as a replaced one is, and loads as the client decides, as today. TJ's pins and check cover the `@tjentic` plugins. | Decided, as the plan's gap row proposed; Tommy can reverse it | **Refuse them, as step 2b's rule does:** the repository wouldn't launch, which Python allows today. Given up: a session's other plugins aren't checked against pins. |
| R15 | The plan in [plan: how TJ works once built](#2-plan-how-tj-works-once-built) decides routes and guarantees. Each stage's pull request designs its mechanism within them. | Decided by Tommy, 4 Dec 2026, as for #151 | **Every mechanism here:** the page grew past ten pages, and each review found more stage-level detail. Given up: each stage's pull request carries a design review of its own. |
| R13 | Done-when 4 and the non-goal "reset, with a copy beside it" change: Rust never opens or moves Python's database, and the Python folders stay untouched for a rollback | Accepted by Tommy, 4 Dec 2026 | **As accepted:** Rust would have to know Python's file names and folders, including the old `tjterm` ones this machine uses, which shapes Rust around Python |

---

## 4. What could go wrong

| # | Risk | What is done |
| --- | --- | --- |
| 1 | Sessions running at the switch lose TJ's tools | You close them first. The agent installs the Rust `tj`, proves one Claude and one Codex session, then reopens yours with `tj recover`. |
| 2 | TJ's records are lost: waits, owned items, offers | Before the switch, the agent lists them from `~/.local/state/tjterm/workflows.sqlite3` into a local file that is never committed, because that database spans every repository on the machine. The pull request gives only counts. Each owning session registers its waits again once reopened. |
| 3 | The R4 or Codex-loading spike fails | The stage stops, and the fallback is put to you |
| 4 | Parallel stages conflict | Stage 1 sets the final layout first. Each stage owns named modules ([delivery](#6-delivery)), and the baseline lists every table. |
| 5 | The final `tj review` can't cover the whole branch | Each stage was reviewed. The final failure is put to you as the gate's owner, never bypassed. |
| 6 | A session merges to `main` during the freeze | Freeze comments and messages went out. The final merge is checked against `main`'s head. |
| 7 | The install fails and leaves no `tj` | The new `tj` is installed and checked before `uv tool uninstall tjentic`. `command -v tj` is checked in a fresh shell. Between the merge and the install, the Python `tj` sees itself behind and refuses its gated commands. Nothing needs it then: the agent installs the Rust `tj` straight after the merge, before any other pull request needs a review. |
| 8 | The old runtime keeps running | The switch stops the Python-era runtime for each state folder it ran in, `~/.local/state/tjterm` on this machine, after you close the sessions, and checks no process remains |
| 9 | A reset moves a database other processes still use, or Windows can't rename it | A reset needs the exclusive lock, so no other TJ process holds the database. Python's files are never touched. |

---

## 5. Tests

| Done when | Case | Tier |
| --- | --- | --- |
| 1 | CI on Ubuntu and Windows puts a `python` and `python3` that fail at the front of `PATH`, so any use of Python fails the job, and removes `uv`. It runs the installer from a fresh clone of the pull request's head, with clean profiles. On Linux, `tj claude` and `tj codex` start under `tmux`. On Windows, they start with a stub client first on `PATH` that records its arguments and exits, which exercises the installed entry point, update check, runtime start and launch arguments without a terminal. On both systems, `tests/it/native` starts each client through its `Driver` with the same arguments in print mode (`claude -p` with stream JSON, `codex exec --json`), and the start message lists the selected plugins at their pins. | CI, native |
| 2 | PR #11's routing cases pass from a Claude session and from a Codex session, each opening its own client, and `tj item status` shows the recipient and lane | Integration, native |
| 3 | No `tj-listener` name, no `pyproject.toml`, `uv.lock`, `MANIFEST.in` or `.python-version`, no `*.py` file, and no `python` or `uv` outside the names of the `python` plugin and the replaced `tjentic-python` marketplace, and the CI step that puts the failing `python` and `python3` first, in `src/`, `tests/`, `scripts/` or `.github/`. The docs check moves from `uv tool run` to documentation-standards' own action ([question 5](#9-open-questions)). | CI |
| 4 | A fresh state folder gets a `store.sqlite3` with exactly the baseline's tables, and a `workflows.sqlite3` beside it is never opened or changed | Integration, real SQLite |
| 5 | For both clients: a stale first record for a deleted worktree still loads the pinned revision, a folder changed on disk is replaced from the pin, and a second mismatch refuses the start, naming the plugin | Native, integration |
| 6 | A pull-request event reaches a Claude session and a Codex session on a machine with no Python, on the pinned plugins | Native |
| 7 | Every flag in [what goes](#210-what-goes) is rejected as unknown | Integration |
| 8 | Each removal in [what goes](#210-what-goes) is listed in the switch's pull request with its commit | Review |
| 9 | Each command runs with Claude's real markers and with Codex's, plus each nested case, and gives that client's documented result | Integration, per command |
| 10 | Pull requests changing a design, critical code, other code, documents, and a mix get L1, L2, L4, L4 and the mix's most capable lane. The old keys are refused. | Unit, integration |

Core step 8's "Standards discovery" case applies: the first request's instructions hold each selected publisher's conventions ([starting a session](#23-starting-a-session)). Its "Without TJ" case applies too, and so do steps 2g's and 2h's cases, except the HTTP switch.

---

## 6. Delivery

Each stage is a pull request into `rust-only`, except stage 10, which goes into `main`. It links its sub-issue of #330, which holds its acceptance cases, taken from [tests](#5-tests) and the core design, and the modules it owns. It updates the docs for what it ships, passes CI and a clean `tj review`, and is merged as a merge commit, so a revert is one commit. The lanes follow `agent:lanes` and `AGENTS.md`: every stage is L3, because each designs its own mechanism ([R15](#3-decisions)) in the critical core.

The order guarantees:
- **A stage starts only after every stage that builds what its cases run.** A stage that finds a missing dependency stops and says so, instead of building it.
- **Each stage leaves `rust-only` building, with CI green.**
- **Each command's stage runs [tests](#5-tests) case 9 for it,** and the stage that removes a thing runs the case that checks it's gone.

| Stage | Builds | After | Hours |
| --- | --- | --- | --- |
| 1 | Layout and store: rename to `tj`, move to the root, delete the Python package, its tests and packaging, `AGENTS.md`'s instructions for them, and [the store](#28-the-store) | the accepted design | 5 |
| 2a | The native test harness and its CI jobs, under `main`'s native check names | 1 | 3 |
| 2b | Step 2g, process groups and the terminal, and the runtime's inherited environment and Windows handles | 1, 2a, [#306](https://github.com/tjentic/tjentic/issues/306) | 3 |
| 3 | Command module and resolver ([one entry](#21-one-entry-who-is-calling), [one port](#22-one-port-two-clients)), and [what goes](#210-what-goes) | 1, #38 | 4 |
| 4 | [Plugins at their pins](#24-plugins-at-their-pins), starting with the R4 spike | 1 | 5 |
| 5a | `tj claude`, its conventions, `tj watch` and the monitor plugin | 2a, 2b, 3, 4, 5c, 8 | 4 |
| 5b | `tj codex`, starting with [#97](https://github.com/tjentic/tjentic/issues/97)'s audit of the Python Codex launcher, then question 4's spike | 2a, 2b, 3, 4, 5c, 8 | 5 |
| 5c | `tj mcp` | 1, 3 | 2 |
| 6a | [Handoff](#25-handoff), `tj item status` and `tj recover <id>` | 5a, 5b | 5 |
| 6b | [Notices](#26-notices), starting with the wake spike | 5a, 5b | 4 |
| 7 | The ruleset, self-update and item checks without Python, under `main`'s names, and the docs check | 2a, 8 | 4 |
| 8 | [Install and self-update](#27-install-and-self-update) | 1 | 3 |
| 9 | [Review lanes](#29-review-lanes), with the settings file left as it is | 3, 4, 8, #38 | 3 |
| 10 | The switch: every setting on the configuration convention, the docs and the notes in other designs, and your machine ([running it](#7-running-it)) | all | 4 |

Stage 10's settings change can't merge into `rust-only` first, because every pull request into `rust-only` is reviewed by the installed Python `tj review`, which reads the old keys at its base. So stage 10 goes into `main`, and any fix after stage 9 goes into it. It also opens one pull request in each repository whose `.tjentic/` files change, merged right after the switch. `require-item.yml` reads both layouts until the last of them merges, then a follow-up removes the old reading, as `personal:replacements` asks of a consumer released separately. [dev-standards#38](https://github.com/tjentic/dev-standards/issues/38) is written alongside stages 1, 2, 4 and 8. The longest chain is 1, 2a, 2b, 5b, 6a, 10: about 25 hours end to end, plus any wait for #38. Up to four sessions run at once.

---

## 7. Running it

- **Before the switch:** your installed Python `tj` keeps working on `~/.local/state/tjterm`. Development runs use scratch folders, as `AGENTS.md` says.
- **Lane overrides:** `~/.config/tjterm/lanes.toml` holds exactly Rust's default ladder for L1 to L6, checked on 4 Dec 2026, so nothing needs converting. The switch checks it again.
- **The switch guarantees:**
  - your sessions are closed first, and reopened after with `tj recover`;
  - the old runtime is stopped first, and no Python-era process remains;
  - you're never without a working `tj`. The Rust `tj` is installed straight after the merge, and checked by its commit and by `command -v tj` in a fresh shell, before anything else needs a review. The uv-installed `tj` goes only then;
  - the other repositories' settings and `require-item.yml` move in the same cutover;
  - one Claude and one Codex session are proven before you're handed back.
- **The rollback guarantees:**
  - it runs while the Rust `tj` can still review. It reverts in the reverse order of the switch, so each revert passes the gate. If the Rust review is what broke, the reverts go to you as the gate's owner;
  - afterwards `tj` follows `main` again and keeps updating, and Python's folders were never touched.

Stage 10's pull request writes the exact steps for both.

---

## 8. Checklist answers

**`rust:design-checklist`**
- **Crates:** one package, `tj`, at the root (core §2.1).
- **Modules:**
  - **New:** `claude` and `codex` (the `Driver` adapters), `mcp` (`rmcp`), `terminal` (Kitty), `update` (install record, `ls-remote` and rebuild), `migrations/`, `tests/it/native`.
  - **Extended:** `revisions`, which reads plugin revision trees today, gains step 2h's downloads and records.
  - **Gone:** `hosts`, which is split between `claude` and `codex`.
  - **New types:** `domain::review::Subject` and `domain::session::Caller`.
- **Visibility:** `pub` only for `main.rs`, `cli` and the tests (core §2.2).
- **Wiring:** `main` reads the arguments, the environment and the clock. It builds the store, both `Driver`s, `revisions`, `terminal` and `update`, and passes them in.
- **Names:**
  - `Caller` is who runs a command.
  - `Subject` is what a review covers.
  - `Folders` is TJ's folders and the client profiles.
  - `tests/it/native` holds the tests that need the real clients.
- **Values:**
  - `Caller`'s constructor fails with `CallerError::BothClients`.
  - `Subject` is a closed enum with `lane()`.
  - `Pin`, `Revision` and `Generation` are as step 2h has them.
- **Entities:** `Transfer` has a `TypedUuid<Transfer>`, assigned before it is stored. `Launch` keeps its ID.
- **Aggregates:** `Item` is the root over its owner and transfers. `accept`, `cancel` and `retry` are methods on it, so an item has one owner.
- **State:** a transfer goes from `Offered` to `Accepted` or `Cancelled`. `accept` returns `Result<_, TransferError>`.
- **Behaviour:** client-specific work belongs to `Driver` implementations, the pin comparison to `plugin::Selection`, and a subject's lane to `Subject`.
- **Events:** no new ones. Notices are message rows with receipts.
- **Ports:**
  - `Driver`, with two real adapters;
  - `plugin::ports::Feed`, from core;
  - `plugin::ports::Revisions`, one real adapter at an external boundary, tested against a local HTTP server.
- **Wire and row types:** row types live in `sqlite`. JSON for `--mcp-config` and `--settings` is built with `serde_json` in `claude`. Codex's `-c` tables are built with `toml` in `codex`, along with R12's wire types in `codex::wire`. No domain type derives serde.
- **Storage:** Diesel, as `diesel:persistence` and `diesel:migrations` say. Each launch record, each set of `loaded` rows and each transfer change is one immediate transaction. Failures map to not found, conflict and unavailable. Two processes migrating at once retry, as core §2.5 says.
- **Errors:**
  - `LaunchError`: `PinMismatch { plugin, pinned, found }`, `ClientMissing`, `Marketplace`, `Store`;
  - `CallerError`;
  - `HandoffError`;
  - `TransferError`;
  - `update::CheckError`, which keeps self-update's outcomes, with `record::ReadError`, `git::HeadError`, `git::ToolchainError` and `cargo::BuildError` as its sources, and the store's `CopyError`;
  - `OpenError`;
  - `ProceduresError::OldKey { key }`.

  A lower error is the source of the variant that names what failed.
- **Panics:** none new.
- **Crates,** compared on crates.io on 4 Dec 2026:

  | Crate | Version | Updated | Dependents | Chosen over |
  | --- | --- | --- | --- | --- |
  | `rmcp` | 3.12.1 | 2 Dec | 2,723 | hand-written JSON-RPC |
  | `diesel_migrations` | 2.4.0 | 13 Nov | 206 | the current hand-run schema; it's Diesel's own migrator |
  | `tar` | 0.4.46 | 18 May | 4,047 | none needed |
  | `flate2` | 1.1.11 | 6 Nov | 9,449 | none needed |
  | `which` | 8.0.6 | 26 Aug | 2,388 | a hand-written search of `PATH`, which on Windows must also handle `PATHEXT` |

- **Tests:** as in [tests](#5-tests). Unit tests sit beside the code. `tests/it` holds a module per area. Its `native` module needs the pinned clients and runs only in its CI jobs ([native checks](#211-native-checks)).
- **Toolchain:** the package is renamed and moved in stage 1. The edition, the pin and `rust-version` are unchanged. The CI gate loses its Python jobs. No `unsafe`.

**`python:design-checklist`:** doesn't apply, because the change deletes the Python.

---

## 9. Open questions

- [ ] **1. R4:** does `--settings` turn off a project's `enabledPlugins` on Claude 2.1.332? (owner: stage 4's spike; Tommy picks the fallback)
- [ ] **2. The Codex wake:** which process runs a woken Codex turn on TJ's plugins, for an open and for a closed session ([notices](#26-notices))? (owner: stage 6b's spike; Tommy decides whether a closed session's notice may be held)
- [ ] **3. Release binaries** for faster updates. (owner: Tommy, after the switch)
- [ ] **4. Codex loading:** does Codex 0.172.0 load TJ's copies through an inline `-c marketplaces={…}` under TJ's own marketplace name, from what source, and only the generation TJ names? Does it take a folder's trust and a hook's trust through `-c`, and developer instructions from a file? If not, the fallback is that TJ checks Codex's own installed copy against the pin and refuses on a difference. (owner: stage 5b's spike; Tommy picks the fallback)
- [ ] **5. The docs check:** documentation-standards has no action for it. If it has none by stage 7, does TJ wait for one or drop the check until it exists? (owner: Tommy, at stage 7)

---

## 10. Change log

<details>
<summary>Change log</summary>

- 5 Dec 2026: stage 7 records how it built CI (§2.12): one required check, `CI complete`, which a change only to documents passes without the native and install jobs; `main`'s ruleset defined in the repository and checked by Rulesets hold, now Rust; the item check with taplo; and `scripts/` removed.
- 5 Dec 2026: stage 8 records how it built the installers and the update check (§2.7): Cargo's `.crates2.json` is the install record, a program no record lists runs in place silently, the lock sits in Cargo's root, the toolchain comes from the followed commit through rustup, `tj review` runs the check now, and the update replacing the program is what retires the old runtime.
- 5 Dec 2026: stage 2a records how it built the native checks (§2.11): `tests/it/native`, ignored outside its CI jobs, with a loopback model and scratch profiles, and its jobs under `main`'s check names on both systems.
- 4 Dec 2026: stage 1 records how it built the store (§2.8), and the Codex cases stage 6b brings back: lock-file turns, a `VACUUM INTO` copy before an in-place reset, `STRICT` tables and the folded tables; stopping an older runtime before a reset and the Codex wake's check are left to later stages, named there.
- 4 Dec 2026: review lanes by kind and the nested `[review]` table added, at Tommy's request.
- 4 Dec 2026: Python leaves the branch first. `Driver` replaces `Screen`. Codex loading keeps Python's inline tables. The wake and the installer are designed, the store lists every table, and the stages are split.
- 4 Dec 2026: `tj recover <id>` is the one way to resume, as #151's L13 decided (R17); delivery and running it state guarantees, and each stage's cases move to its sub-issue (Tommy).
- 4 Dec 2026: the Rust `tj` is installed before the other repositories' pull requests; the rollback reverts the item check's follow-up first; stage 7 no longer claims the launch cases; stage 9 waits for the update check; other marketplaces' plugins are left out and named (R16).
- 4 Dec 2026: other repositories' settings move in stage 10's cutover; the update check gates today's commands; replaced marketplaces stay turned off; delivery keeps its claim and uncertain state; clients start in the starting or recorded folder; other marketplaces load as today (R16).
- 4 Dec 2026: the rollback reverts this repository last; step 2g waits for the harness; the launchers wait for `tj mcp`; installs are `--locked` and name their commit.
- 4 Dec 2026: the native harness and step 2g get their own stages before the launchers, which call the update check; stage 10 is the pull request into `main`; the rollback reverts while the Rust `tj` can review; `design` is always selected; other marketplaces' plugins stay the vision's open question.
- 4 Dec 2026: conventions have one route; `design` stays on in every session; an owner change moves its waits; stage 5a waits for #306 and takes the launch cases; the rollback installs the old `tj` before reverting.
- 4 Dec 2026: [plan: how TJ works once built](#2-plan-how-tj-works-once-built) states routes and guarantees, and each stage designs its mechanism (Tommy, R15); #97's audit opens stage 5b; the rollback follows `main` again.
- 4 Dec 2026: `TJ_HOST` and `TJ_LAUNCH` go, as the vision says; damaged revision folders are replaced; opening the store takes turns; the review keeps the default branch's selection; Codex gets conventions on resume too.
- 4 Dec 2026: Claude's conventions go through a file; a resumed Codex thread keeps its first conventions; `tj mcp` gets Codex's environment; the review reads the selection at the head and holds `loaded` rows; copies are kept apart per state folder; the update reads the target's toolchain; the store is `store.sqlite3`.
- 4 Dec 2026: conventions go into the instructions; every setting follows the configuration convention (Tommy); folders follow the environment; launch commands pass the client's exit code through; installs that don't follow a branch aren't updated; stage 7 waits for handoff and notices.
- 4 Dec 2026: a handoff stays on the sender's client; `tj item status` replaces `tj workflow status`; `tj review` reads the pinned revisions; in a folder Codex doesn't trust, TJ asks the trust question and trusts its own pinned plugins' hooks (Tommy); `revisions` and `copies` keep hashes; each review subject has its own procedure.

</details>

Not verified: R4, Codex's `tj` marketplace through inline `-c`, the format of `.crates2.json`, and `cargo install`'s time on Windows. Code read at `f2ac792` on 4 Dec 2026.
