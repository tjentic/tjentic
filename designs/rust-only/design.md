# Design: one `tj`, in Rust, with no Python

| Fact | Value |
| --- | --- |
| Status | Accepted by Tommy, 4 Dec 2026 |
| Level | Full, confirmed by Tommy on 4 Dec 2026 |
| Requirements | [requirements.md](requirements.md), accepted by Tommy on 4 Dec 2026, with R13's change accepted the same day |
| Item | [#330](https://github.com/tjentic/tjentic/issues/330), with [#331](https://github.com/tjentic/tjentic/issues/331) |
| Follows | [Core design](../core.md): §2.1 layout, §2.2 modules, §3.1's `Driver` and its "Claude's own screen" column, step 2g and step 2h |
| Departs from | The core design's [build order](../core.md#6-build-order) and "Running the Rust sessions before cutover", §2.5's "Who migrates", step 8's migrations case and the build order's dependencies; step 2b's refusal of other marketplaces, and §3.2's disabling of every other plugin on a Codex thread (R16); §2.5's at-least-once delivery, which gains a claim and an uncertain outcome; §3.2's and step 2h's `plugins/cache/tj/` path, which becomes one marketplace per copy with the state folder's key, with step 2h's "Staged outside the plugin" and "Newest sorts last" cases; the [self-update design](../self-update.md)'s D5, D8 and D11, uv and the Python launcher; the [review gate](../review-gate/design.md)'s §2.2, where the calling client reviews, D6, one lane for every review, and §2.3 and D11, the `review` and `review-documents` keys, with its requirement 2, and the vision's line naming those keys; core's move of `lanes.toml` by `tj` and its §2.5 and step 2f at-least-once delivery. Each page carries a note marking it. |
| Code read | `main` at `f2ac792`, 4 Dec 2026 |

### In 30 seconds

- **One branch, fourteen stages, one merge.** The branch `rust-only` deletes the Python in its first stage. Every later stage builds Rust on its own, as a pull request into the branch with its own review. `main` takes the whole branch once. `main` is frozen until then, so your installed `tj` doesn't change while it's built, with [two exceptions](#10-change-log), for #435 and #456, which the switch carries over (§2.3).
- **Rust has its own database and folders.** It never opens Python's. Your Python data stays where it is, untouched, for a rollback.
- **Every command starts the same way.** `main` works out once which client and conversation is calling. The command then runs that client's side through core's `Driver` port. Every session loads exactly the pinned plugins, from TJ's own copies, or refuses to start and names the plugin.
- **A review's lane comes from what the pull request changes.** The agent being reviewed can't choose it.
- **The installers and self-update use `cargo`.**

---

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
- the user's terminal;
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
- **Commands keep their documented forms,** except resume. **`tj recover` takes the forms of [#151's L13](https://github.com/tjentic/tjentic/pull/151) that the switch needs** ([R17](#3-decisions)): `tj recover <session id>` is the one way to resume, finding the session's client and recorded folder itself; `tj recover --search TEXT` searches what a bare text searches today; and bare `tj recover` lists recent conversations, as today. Without a flag, its scope is the project inside a Git checkout, and outside Git the current folder and every folder under it, which stands in for `--project`. `tj recover --all` stays: it lists recoverable sessions from every project, whatever folder it runs from (Tommy, 5 Dec 2026). L13's `--list`, `--open` and reopening unfinished work come with #151's session lifecycle after the switch, and a tab name with [#310](https://github.com/tjentic/tjentic/issues/310). Every `--resume` flag goes, on `tj claude`, `tj codex` and `tj recover`, with `tj recover`'s `--project`.

### 2.2 One port, two clients

- **`domain::client::Client` is the only client type.** `domain::owner::Host` goes.
- **The session service drives a client through core's `Driver` port.** This change gives `Driver` two operations, each with a reason:
  - **`start`:** the client's own screen, with its arguments, environment, plugins and TJ's tools ([how stage 5a built it](#23-starting-a-session));
  - **`deliver`:** a notice.

  `claude::Driver` and `codex::Driver` implement them. Core steps 3 and 6 add the other operations to the same port, so nothing here is thrown away later.
- **A command means the same from either client.** `tj review`'s reviewer is Claude from a Claude session, a Codex session or a shell, until Codex can be confined ([#337](https://github.com/tjentic/tjentic/issues/337)). A shell still names `--host`, as the review gate's D5 decided, and `--host codex` is refused, as today.

### 2.3 Starting a session

`tj claude` and `tj codex` each guarantee, in this order:

1. **The build is current** ([install and self-update](#27-install-and-self-update)).
2. **The runtime runs** (step 2f's `ensure`).
3. **The plugins are the pins.** TJ reads the project's selection (step 2b), plus `design`, which the vision requires in every session, and the marketplace's default-branch commit, or the last one read when GitHub can't be reached. Every folder the client will load holds exactly the pinned commit's content: nothing the client would load, such as a skill, hook, agent, command or setting, is changed, missing or added. A folder that fails is replaced from the pin once. A second failure, or a failed download, refuses the start. The refusal names the plugin, the pinned commit and what was found, and is recorded as a `Report`. *Reversed in part on 12 Dec 2026 (Tommy): TJ adds no `design` to the selection, and an empty selection reads no marketplace; see the change log and the [project-standards docs](../../docs/project-standards/README.md).*
4. **The launch is recorded, and the client starts** in the foreground in its own process group (step 2g), with no parent session's markers and none of the variables that point Git at another repository (`worktree::LOCATION_VARIABLES`) in its environment. It starts in the folder `tj` was started from, or on resume in the session's recorded folder, as `docs/sessions/README.md` promises. A resume is refused, saying why, when another live terminal or process holds the session or its recorded folder is gone.

| Part | Claude | Codex |
| --- | --- | --- |
| Conversation | `--session-id <id>` or `--resume <id>`, with `--system-prompt-snapshot off` | `--no-daemon`, `--cd` with the folder from step 4, and `resume <id>` when resuming. A new thread has no ID before launch. It is bound to its launch exactly, through a launch label in its instructions and its rollout, and never to a subagent's thread. A launch that can't be bound records a `Report`. |
| TJ's instructions and conventions | `--append-system-prompt-file`, so no command-line limit applies, and `--disallowedTools` as today | `developer_instructions`, appended to the user's own, on a new thread and on resume. Codex applies text given on resume only after the thread's next compaction (core §3.2's measurement). Until then a resumed thread keeps its first conventions, and the plan records the gap. A text too long for the command line goes through a file if Codex has a route. Otherwise the start is refused with a `Report` ([question 4](#9-open-questions)). |
| Plugins | `--plugin-dir` on each pinned revision. Claude's own copies of selected `@tommystandards` plugins are turned off ([R4](#3-decisions)). | TJ's own copies ([plugins at their pins](#24-plugins-at-their-pins)), enabled with inline-table `-c` settings, as Python does, because Codex splits a `-c` key on every dot. Every other copy of each is disabled. In a folder Codex doesn't trust, TJ asks the trust question first. A yes is recorded in `trusted_folders`; on a no, Codex starts with no project selection, as for an untrusted folder today, and TJ asks again next time ([R14](#3-decisions)). TJ trusts the hooks of the plugins it loaded at their pins, so Codex never asks about them. Hooks from anywhere else stay Codex's choice. |
| TJ's tools | `--mcp-config` naming `tj mcp` | `-c mcp_servers.tj.…` as dotted keys, as Python passes them, so the user's own servers stay. `tj mcp` gets the environment it needs to find the same folders, profiles and tokens as the session: Python's list, plus `CODEX_HOME`, `CLAUDE_CONFIG_DIR` and the state and cache folders' variables. It keeps Python's 300-second tool timeout. |
| Notices | TJ's monitor plugin, which runs `tj watch`, written per build of TJ, so an update never leaves it stale | 2.6 |
| Model and effort | A handoff's lane through `domain::lane`. Otherwise the client's own default. | The same. The lane's family becomes Codex's newest model with that name ([R12](#3-decisions)). |

**Conventions:** TJ composes the selected conventions from the pinned revisions with step 2c's `domain::standards`, because a client lists only a skill's name and description. That meets core step 8's "Standards discovery" case on the first request.

**From `main` during the freeze.** [#439](https://github.com/tjentic/tjentic/pull/439), [#457](https://github.com/tjentic/tjentic/pull/457) and [#461](https://github.com/tjentic/tjentic/pull/461) changed the Python `tj` while this branch was built. Each maps to the Rust `tj` as follows, and each Python case that applies is a Rust test:

- **#439, the selected conventions in Claude's system prompt.** This is already the route above. The Python file of conventions under the state folder, its notice that Codex gets none and the handoff sender's check of the recipient's conventions have no Rust counterpart, since a Rust launch composes its own, Codex's included. Brought across: a convention whose folder name is empty or holds whitespace, `"`, `<`, `>` or `:` would break its tag and stops the start; and a `SKILL.md` with CRLF line endings, as a checkout on Windows may hold, reads as published, in TJ's copies and Claude's installs alike, which settles [#449](https://github.com/tjentic/tjentic/issues/449).
- **#457, personal plugins from any marketplace but a replaced one** (Tommy, 6 Dec 2026, [#456](https://github.com/tjentic/tjentic/issues/456)). `plugin::Selection` keeps such a plugin apart by its `Identity`, and `tj selection` and each start name it; an entry that isn't one `<plugin>@<marketplace>`, or names a replaced marketplace, is refused. Committed plugins of other marketplaces are still left out (R16). A Claude session takes the plugin's conventions from Claude's own install, which `claude::installs` finds in Claude's `plugins/installed_plugins.json`, read only: a managed install, or else the first at user scope or at local or project scope in the same repository, any worktree. A start with no such install is refused with the command that installs it, and two plugins of one name that share a convention's name are refused. The plugin's name follows its own marketplace's rules, so TJ refuses only a name its conventions' tag can't hold, as the Python `tj` did. Codex gets none of its conventions, and `tj review` never names it. The Python `tj plugins update` and `check`, which refreshed and checked such a plugin's marketplace and install, have no Rust counterpart: TJ doesn't manage a client's own plugins.
- **#457, a review against the project's selection alone.** Not carried over: the Rust `tj review` keeps §2.9's rule and applies the clone's personal `tommystandards` plugins, as a session there loads them, though never a plugin of another marketplace. *Awaiting Tommy.*
- **#461, Codex ignoring an unreadable personal layer.** Not carried over: a Rust Codex session loads the personal layer's `tommystandards` plugins at their pins, so a layer it can't read stops it, as it stops Claude. *Awaiting Tommy.*
- **Whether Claude enables a personal plugin** isn't checked, as the Python `tj` did through `claude plugin list`: only Claude knows which settings apply across worktrees. A disabled install still gives its conventions. *Awaiting Tommy.*

None of the marketplace's plugins has a `SessionStart` hook on 4 Dec 2026, checked in Claude's plugin cache, so TJ's instructions are the conventions' only route, and each reaches a session once. Stage 5a updates `docs/project-standards/README.md`, which still describes publishers' hooks.

**Permissions:** each client's own permission settings, such as your bypass mode, carry over unchanged, because `--settings` adds a layer and `-c` overrides only the keys it names.

**Plugins enabled at the user level:** a `@tommystandards` plugin is turned off unless the project selects it or TJ requires it, as it requires `design`, because a selection lives in the repository. Plugins from the replaced marketplaces, `tjentic`, `tjentic-project`, `tjentic-rust`, `tjentic-python` and `tjentic-learning`, are left out of selections and their installed copies turned off, as `Marketplace::REPLACED` does today. *Reversed in part on 12 Dec 2026 (Tommy): TJ requires no plugin, so it requires no `design`; see the change log and the [project-standards docs](../../docs/project-standards/README.md).* *Renamed on 19 Dec 2026 (Tommy, [#546](https://github.com/tjentic/tjentic/issues/546)): on 4 Dec the marketplace was `tjentic`, so this read "a `@tjentic` plugin" and listed the four `tjentic-` marketplaces; `tjentic` joined them with the rename. See the change log.*

Plugins from other marketplaces, enabled by you or by a repository, load as each client decides today, and TJ doesn't turn them off on a Codex thread ([R16](#3-decisions)). One that a repository enables is left out of TJ's selection and named, as a replaced one is, so the repository still launches, and `tj review` names it as not reviewed against, as today.

Whether a TJ session should turn them off is the vision's open question, which is yours, and the switch doesn't change it.

**How stage 5a built it** ([#356](https://github.com/tjentic/tjentic/issues/356)):

- **The port.** `domain::session::ports::Driver` is core's driver port with what a launch needs; 6b adds `deliver`. Its client is the associated constant `CLIENT`, and its `Error` type is the driver's own.
  - `place()` says where the client loads plugin copies from, for `prepare`.
  - `admits(folder)` says whether the repository's own selection may load there. Claude always admits; Codex asks the trust question here (R14). A folder not admitted, or outside Git, loads only the plugins TJ requires. *Reversed in part on 12 Dec 2026 (Tommy): TJ requires no plugin, so a folder not admitted loads none; see the change log and the [project-standards docs](../../docs/project-standards/README.md).*
  - `start(&Start) -> Screen` gives the client's own screen: its program, arguments and environment, and the conversation when the driver names it before the start. `Start` holds the launch's ID, the conversation (`Conversation::New` or `Resume(handle)`), the folder, the held plugin copies, the composed conventions, an optional lane setting, an optional title and a scratch folder the driver may write the screen's files into.
  - `bind()` names the conversation a screen opened without naming it first, after the client exits; `None` when it can't be told.
  - The operations are `async`, as `prepare`'s ports are, and the trait carries the crate's `async_fn_in_trait` expectation.
- **The session service** is `cli::launch::open`, because it composes adapters: the update check, the runtime, the store, GitHub and the driver. Each launcher, and 6a's `tj recover <id>`, calls it with a driver and an `Opening`. In order:
  1. The update check (stage 8's `require_current`), then the folder: a folder that is gone refuses the start.
  2. Ending signals are taken, so a closed tab still ends what the launch started.
  3. The runtime is reached and its link held for the whole session, so the runtime polls and sweeps what a killed launch leaves. It is reached before the store opens, so an older build's runtime retires first.
  4. The selection, its notes as `tj selection` prints them, then `prepare` with the `gh auth token` token. A start from a marketplace read earlier says so.
  5. The conventions are composed from the held copies' trees, once each.
  6. The launch gets a scratch folder, `<state>/launches/<launch id>/`, removed however the launch ends.
  7. `driver.start`, then `open_launch`: a session another live launch holds refuses the resume, naming the TJ process (`TakeOverError::Busy`).
  8. The client runs in the foreground in its own process group, without any parent session's markers. Its group is recorded under TJ's process until `ending::end` has run, after a normal exit too.
  9. `bind` when the screen named no conversation, then `end_launch` ("closed", or "not-started" when the client couldn't start). A launch that can't be bound records one `Report` and still ends.
  - `tj` exits with the client's code, 128 plus the signal that ended it, or 143 when TJ itself was asked to end.
- **Claude's screen** is `claude::Driver`, which finds `claude` on `PATH`:
  - `--session-id` with a new ID, or `--resume <id>`, then `--system-prompt-snapshot off`, and Python's `--disallowedTools` (`SendFeedback`, and `gh api` on commit statuses).
  - A title becomes `--name=<title>`, with `CLAUDE_CODE_DISABLE_TERMINAL_TITLE=1` so Claude keeps TJ's tab title.
  - TJ's instructions, the handoff hint and then the conventions, go in `<scratch>/instructions.md`, passed with `--append-system-prompt-file`.
  - `--plugin-dir` on each held copy, then on the monitor plugin.
  - `--settings` with `enabledPlugins` set to `false` for each held plugin as `<plugin>@tommystandards`, and for every plugin of the tommystandards marketplace or one it replaced that the profile's `settings.json` or a project's `.claude/settings.json` or `settings.local.json` enables, from the folder up to its repository's root (R4). Other marketplaces' plugins are left to Claude.
  - `--mcp-config` naming `tj mcp` with `alwaysLoad`, from the running program's own path.
  - A lane's setting becomes `--model <family> --effort <effort>`.
- **The monitor plugin** is written once per build to `<cache>/monitor/<hash>/`, where the hash is of the program's path: `.claude-plugin/plugin.json` and `monitors/monitors.json`, whose one monitor runs `<tj> watch`, the path shell-quoted. It is written into a staging folder and renamed into place, so no session sees half of it, and an update that moves the program gets a new folder.
- **A killed launch.** When a session leaves the runtime, the runtime now clears plugin copies as well as reaping process groups. So the holds of a launch killed outright go at once, and then each folder only it used, rather than at the next hold (core's "A killed session's rows").
- **The GitHub API** is `https://api.github.com`. Only a development build takes another, through the hidden `--github-api` flag stage 9 added to `tj selection` and `tj review`, which `tj claude` and `tj codex` take too, so an installed `tj` can't be pointed at other pins; the tests use it for their local GitHub.
- **Tests.** `tests/it/claude.rs` starts `tj claude` with a stand-in `claude` and a local GitHub: the folder, the arguments, each convention once, the markers, a refused download naming the plugin, the launch's rows and process group gone after it ends, and a launch killed with `SIGKILL` leaving no client, group or hold. `tests/it/native/delivery/launch.rs` starts the real Claude through `tj claude`, with a wrapper adding print mode, and checks case 1's start message lists the selected plugins at their pins, case 5's stale record of a deleted worktree, and core step 8's standards discovery on the first request.
- **Awaiting Tommy:**
  - the session service lives in `cli::launch` rather than in `domain::session::service`, because every step it orders is an adapter's;
  - the Claude driver chooses a new conversation's ID;
  - `CLAUDE_CODE_DISABLE_TERMINAL_TITLE` is set only when TJ names the tab;
  - TJ doesn't set `CLAUDE_CODE_SESSION_ID` for the monitor and `tj mcp`, which Claude gives its children;
  - 143 when TJ is asked to end, and 1 for a Windows exit code above 255;
  - the handoff hint is in the instructions before 6a ships `tj handoff`;

**How stage 5b built Codex's side** ([#357](https://github.com/tjentic/tjentic/issues/357)):

- **The audit and the spike.** [#97](https://github.com/tjentic/tjentic/issues/97)'s audit of the Python launcher at `f2ac792` is [on #357](https://github.com/tjentic/tjentic/issues/357#issuecomment-7425064736): 72 behaviours, each kept as a case or dropped with a reason, and Tommy [answered its open rows](https://github.com/tjentic/tjentic/issues/357#issuecomment-7425522125) on 4 Dec 2026. [Question 4](#9-open-questions)'s [spike](https://github.com/tjentic/tjentic/issues/357#issuecomment-7425157995), on Codex 0.172.0, answers that question.
- **The port.** `codex::driver::Driver` implements stage 5a's `session::ports::Driver`, whose session service, `cli::launch::open`, runs the update check, the runtime, the selection, `prepare`, the launch's record, the terminal and its end for both clients. Codex adds two operations to the port, which Claude answers trivially: `admits`, before the selection, and `bind`, after the client exits.
- **Trust** (R14). `admits` reads Codex's `config.toml` (`codex::trust`) and takes the nearest record: the folder, its worktree's root, then the main worktree's, as Codex does. A folder Codex trusts loads its repository's selection. Otherwise TJ looks up its own record, `trusted_folders`, under the Codex profile and the worktree's root, or the folder outside Git, which Codex records when you trust it. With no yes there, TJ asks on the terminal and records the answer. A yes loads the selection and passes `-c projects={"<folder>"={trust_level="trusted"}}`. A no, or no terminal to ask on, loads only the plugins TJ requires and passes `trust_level="untrusted"`, so Codex doesn't ask a second time. TJ asks again at the next start until the answer is yes (awaiting Tommy: R14 says TJ remembers the answer, and the audit's row 34 has a no asked again; the table keeps both answers, and only a yes is final). *Reversed in part on 12 Dec 2026 (Tommy): TJ requires no plugin, so a no loads none; see the change log and the [project-standards docs](../../docs/project-standards/README.md).*
- **Plugins.** Each of TJ's copies is on as `<plugin>@<Replica::marketplace()>`. Every other `@tommystandards` plugin, and every plugin of a replaced marketplace, that Codex's merged settings turn on is off, read through `config/read` from an app-server started with the same settings, so the folder's own `.codex/config.toml` counts once trusted. All go in one inline `-c plugins={…}`, which Codex merges with the user's own. TJ declares no marketplace (question 4).
- **Hooks.** The same app-server's `hooks/list` for the folder names each hook's key and hash. Each hook whose plugin is one of TJ's copies is trusted with `-c hooks={state={"<key>"={trusted_hash="<hash>"}}}`, the hash being the part of `currentHash` before its `/`. Hooks from anywhere else stay Codex's choice.
- **Feature switches.** `-c features.plugins=true` and `-c features.hooks=true` go on every TJ launch, whatever the user's settings say, as Tommy decided on 4 Dec 2026; the settings file isn't touched.
- **Instructions.** `developer_instructions` is the user's own text from `config/read`, which `-c` would otherwise replace, then `TJ managed launch <launch ID>`, then the composed conventions, apart by blank lines (`codex::instructions`). It goes on a new thread and on resume. A command line the system can't start, one argument over Linux's 128 KiB or a line over Windows' 32,767 characters, refuses the start, naming the length; the service records the `Report`. Python's handoff hint waits for stage 6a's `tj handoff`, since the hint may name only commands `tj --help` lists.
- **TJ's tools and the screen.** `--no-daemon`, the dotted `mcp_servers.tj.*` keys §2.12 lists, `-c tui.terminal_title=[]` so the tab keeps TJ's title, then `--cd <folder>`, or `resume --cd <folder> <thread>`. `codex::Program` finds `codex` on `PATH` and runs it by its resolved path. On Windows it takes `codex.exe`, or else, behind npm's `codex.cmd`, the program the `@openai/codex` package installs (`@openai/codex-win32-x64` or `-arm64`, under `vendor/<target>/bin`, nested or hoisted, as the package's `bin/codex.js` finds it), so TJ starts Codex in its job itself, not `cmd.exe` and Node, whose ending would leave Codex running ([#415](https://github.com/tjentic/tjentic/issues/415)). A `PATH` that can't be searched is an error of its own, not a missing Codex; its commands drop only a parent session's markers and the variables that point Git at another repository, so the user's own `CODEX_*` settings, such as `CODEX_SQLITE_HOME`, reach the app-server as they reach the screen. The runtime's wider rule (§2.13) is for its sharing.
- **Every process that starts or resumes a thread loads the same plugins.** Each app-server TJ starts for a folder gets the trust, plugin and hook settings; the one that only lists threads after exit gets none. Each starts with `processes::child::Child::start(Seat::Apart)` from the main thread, with `Child::take_pipes`, and is ended before the operation returns. They aren't recorded in `process_groups`: if `tj` is killed meanwhile, their input closes and they exit.
- **Resume.** Before the terminal opens, an app-server's `thread/resume` with `excludeTurns` takes the thread's writer and lets it go on closing. Codex refusing it for an active writer refuses the start with Python's message, which names `codex app-server daemon stop`. A thread or folder other than the one asked for refuses too. `tj recover <id>` (stage 6a) is the only caller.
- **Binding.** `bind` starts an app-server with no settings and lists the current account's CLI threads in the folder, newest first, back to the second before `start` (`codex::binding`). The thread is the one, not a fork or a subagent's, whose rollout holds the exact instructions as a developer message, so a user message quoting them doesn't count. None or several give an error, which the service records as a `Report`, and the launch stays unbound.
- **`codex::wire`** holds hand-written types for the five calls this stage makes: `initialize`, `config/read`, `hooks/list`, `thread/list` and `thread/resume`. Each answer reads only the fields TJ uses. R12's other nine belong to stages 6a and 6b.

### 2.4 Plugins at their pins

This is core step 2h, without the `reqwest` switch. It guarantees:
- each pinned revision is downloaded once and unpacked so that no reader sees a half-written folder;
- only the runtime writes plugin folders, and a folder that a session or a review still uses is never deleted or changed. A damaged folder is replaced by a new one, while the old one stays for its users;
- what each folder should hold is recorded for as long as the folder exists, so a check after a reset or a crash can tell. A folder TJ can't vouch for is deleted and fetched again;
- state folders that share one `CODEX_HOME` never share or delete each other's Codex copies. So their copies sit under a name that carries step 2f's key for the state folder, not core's `plugins/cache/tj/`;
- TJ never writes Claude's `installed_plugins.json` or Codex's `config.toml`, so a stale record in either can't decide what a TJ session loads.

TJ also loads `personal`, the user's own standards plugin, in every session, as it loads `design`, so the user's rules reach every repository and machine (Tommy, 4 Dec 2026, [#355](https://github.com/tjentic/tjentic/issues/355)). A repository that doesn't select it still gets it at its pin. *Reversed on 12 Dec 2026 (Tommy): TJ no longer loads `personal` or `design` in every session; a user selects `personal` in the clone's personal layer. See the change log and the [project-standards docs](../../docs/project-standards/README.md).*

**How stage 4 built it** ([#355](https://github.com/tjentic/tjentic/issues/355)):

- **The required plugins.** `plugin::Selection` adds `design` and `personal` to every selection, each named as required by TJ rather than by a file. Outside Git a selection holds only these two. *Reversed on 12 Dec 2026 (Tommy): `Selection::REQUIRED` and `with_required` are gone, so a selection holds only what a file names. See the change log and the [project-standards docs](../../docs/project-standards/README.md).*
- **The marketplace at launch.** The session asks GitHub for `tommystandards/marketplace`'s default-branch commit, `GET /repos/tommystandards/marketplace/commits/HEAD` with the last `ETag` in `If-None-Match`, so an unchanged marketplace costs one 304. Only a new commit fetches its `.claude-plugin/marketplace.json`. The store's `marketplace` row keeps the commit, its `ETag` and its manifest. When GitHub can't be reached, or answers with an error or a body TJ can't read, the session uses that row and records one `Report`; with no row it refuses. A read stopped by the process's ending uses no row and records nothing: the launch ends, as it does for any other wait. A new commit whose manifest doesn't parse or lists an entry TJ refuses refuses the start by name, and the row isn't used instead. `Remote` and `Archives` send the token their caller gives, and none when it gives none; the launchers (stages 5a and 5b) pass the one `gh auth token` prints. This replaces Claude's registered copy of the marketplace and its `git` check, which stage 1 left without a deadline (#389); stage 9 removes that check with `tj review`'s installs.
- **Sources.** Every marketplace entry is a GitHub repository, with the plugin at its root (`url`) or in one folder (`git-subdir`). Any other source is refused by name, as an unknown kind is today. Each revision is downloaded as the repository's tarball at the pin, through `GET /repos/<owner>/<name>/tarball/<commit>`.
- **Only the runtime writes.** A session sends the runtime one `Hold` frame (protocol 2) naming its process, the place it loads from and each plugin's pin and source. The runtime does all the work holding `revisions.lock` in the state folder, on a blocking thread with its own store connection, so two sessions asking for one revision cause one download and get the same folder, and a retiring runtime finishes a copy before its successor clears. A session whose runtime leaves before it answers asks the successor. The successor's first sweep runs in the background, so no session waits for it to start. It makes a Codex profile's path canonical first, so one profile has one spelling. It answers `Held`, with each copy's folder, or `Refused`, naming the plugin, the pin and what was found.
- **Copies and generations.** Each copy is a row of `copies`, naming the revision and the repository and folder its files came from, so a source the marketplace corrects at the same commit is fetched again; its `AUTOINCREMENT` number, which `SQLite` never reuses, is its generation, and it is above every number a folder in its place already has, so a folder a reset forgot and a sweep couldn't remove never shares a new copy's name. A revision is downloaded once into TJ's own folder, `<state>/revisions/<plugin>/<generation>-<short commit>/`, which Claude's `--plugin-dir` and `tj review` read. A Codex copy is copied from that verified folder, never downloaded again, to `$CODEX_HOME/plugins/cache/tj-<key>-<generation>/<plugin>/<short commit>/`, and Codex enables it as `<plugin>@tj-<key>-<generation>`, where `<key>` is step 2f's key for the state folder. One marketplace name per copy follows question 4's spike on [#357](https://github.com/tjentic/tjentic/issues/357): Codex can't be told a generation among several folders, and a declared marketplace makes Codex replace TJ's folders, so TJ declares none. A folder is never changed after it is written.
- **Whole or nothing.** A tree is unpacked into a staging folder beside its place, `<state>/revisions-staging/` or `$CODEX_HOME/plugins/tj-staging-<key>/`, on the same file system and never under `cache/`. Its row and its file records are one transaction, written before the staging folder is renamed into place whole, so a folder never exists without its record. Unpacking keeps only regular files and folders: a symbolic or hard link is left out, as is any path outside the plugin's folder and any whose part isn't one plain name on every system, such as `C:store` or one with a backslash.
- **What a folder should hold.** `copy_files` records each file's path, its SHA-256 and whether it is executable, as the tarball gave them. Before every hold, the runtime reads the folder again and compares it with that record: a file changed, missing, added or unreadable fails. A copy that fails is replaced by a new generation from the pin, once; the old folder stays for whoever uses it. If the new copy fails too, or the download fails, the hold is refused, and the session records the refusal as a `Report`.
- **Holds.** A `loaded` row names a copy, the holding process and its start time, written in one transaction before the runtime answers, so no folder a session chose can go before its client loads it. A process that has exited, or whose ID another process now has, holds nothing.
- **Clearing.** At each start and before each hold the runtime removes staging folders, folders of its places without a row, rows whose folder is gone, but not one it can't look at, and the holds of processes that have gone. It then deletes each copy no `loaded` row names unless it is the newest of its plugin in its place, folder first, then row. Clearing is best effort: what can't be removed is logged and left for the next sweep, so one stuck folder never refuses a hold. Copies in another state folder's places have another key, so it never sees them.

  A session's `ipc::link::Copies` holds the store's lock shared for as long as it lives, and the launchers keep it until their client exits, so no build resets the store while a session uses its copies (§2.8). A reset then drops these rows, so the next sweep deletes every copy TJ can no longer vouch for, and the next hold fetches them again. The runtime hands out each folder without Windows' `\\?\` prefix, which clients can't take as a plugin root.
- **What the launchers use.** `plugin::service::prepare` reads the pins, resolves the selection, asks the runtime for the copies and records a `Report` for an offline start or a refusal. Stages 5a, 5b and 9 call it: Claude passes `--plugin-dir` for each copy and turns off its own copies with `--settings` (R4), Codex enables each copy's marketplace name, and `tj review` reads the copies' conventions.

### 2.5 Handoff

- **`tj handoff` keeps every behaviour in the [workflows topic page](../../docs/workflows/README.md#hand-off-a-task)** and passes the routing cases from [PR #11](https://github.com/tjentic/tjentic/pull/11).
- **The recipient runs on the sender's client, as today:** a handoff from Claude opens Claude, and one from Codex opens Codex. Both clients can hand off. Choosing the other client would be a new feature, outside the requirements.
- **`tj workflow status ITEM` becomes `tj item status ITEM`.** It shows the item's owner, each transfer with its recipient and lane, the pull-request waits and each notice's receipts, as the workflows page describes. `hold` and `release` pause a workflow run between foreground runs, so they leave with `tj workflow` for #334, and a notice no longer checks a hold.
- **`tj recover <session id>` reopens a session** through its recorded client's `Driver`, in its recorded folder.
- **The recipient opens in a tab or window of the user's terminal through the `terminal` adapter**, on the lane's model and effort.
- **Ownership and transfers are Rust tables, and their rules live in `domain::item`.** The `pr_eligible` view becomes a domain query with unit tests.

**How stage 6a built it** ([#359](https://github.com/tjentic/tjentic/issues/359)), in the switch's pull request:

- **The rules.** `domain::item::handoff` holds an `Item`: its name in a worktree, its client, its owner and whether it is a new task no recipient has accepted. It also holds a `Transfer` with three states, offered, accepted and cancelled. `Transfer::offer` refuses:
  - an item the caller owns, whose work stays in its tab;
  - from a shell, an item a session owns, naming the session and `tj recover <id>`;
  - an item of the other client;
  - a closed item;
  - a second offer while one waits;
  - `--to` the owner.

  A new task's item records its sender, but `is_owned` is false until a recipient accepts, so cancelled offers leave it nobody's work, as the workflows page says. `accept` takes only the named recipient. `cancel` works only while the offer waits. `tab_title` keeps the page's 6 words and 32 characters, and refuses a title that is only a number.
- **The store.** `sqlite::handoffs` writes an offer whole, in one transaction: a new item, the first title, the transfer, `offers`, `lane_decisions` with a hash of the lane, reason, action and recipient, and `recipient_launches` with the assignment. A rerun with the same action and recipient repeats the waiting offer. One that differs only in lane or reason is refused. `accept_transfer` moves the item to the recipient only while its owner is still the one offered from, so `pr_owner_changed` moves its waits. `item_status` reads the item, its transfers with their lanes, its waits, and its owner's messages with their receipts.
- **The tab.** Stage 6a opened it in Kitty alone. [#635](https://github.com/tjentic/tjentic/pull/635) replaced that, and is built: any terminal works ([#505](https://github.com/tjentic/tjentic/issues/505), [R18](#3-decisions)).

  TJ finds the terminals to try before it records the offer. With none, the handoff is refused and nothing is recorded:

  | Order | Terminal | When |
  | --- | --- | --- |
  | Alone, in place of the rest | The user's own command | `config.toml` has a `[terminal]` table. On Windows over SSH the handoff is still refused, since the desktop starts the command and there is none |
  | 1 | tmux, Kitty with remote control, or Ghostty, by its own command, which opens a tab beside the sender's | The sender runs under it, which `terminal::detect` checks against TJ's parent processes |
  | 2, with a display | The default terminal: `open` on macOS, `explorer.exe` on Windows, and on Linux `$TERMINAL`, `xdg-terminal-exec` or `x-terminal-emulator` | A desktop is there: not over SSH, and on Linux `DISPLAY` or `WAYLAND_DISPLAY` is set |
  | 2, with no display | A detached tmux session, whose attach command TJ prints | Linux and macOS, with tmux installed |

  - **The script.** Every terminal runs one file, which `terminal::script` writes: it sets the variables and the title, runs the recipient, and waits for Enter. It has a new random name in `transfers` in TJ's state folder, never a shared temporary folder. On Unix TJ creates its folders readable by their owner alone, and the script is mode `0700`. A script older than a day is removed at the next handoff.
  - **Quoting.** A title is text an agent chose, so no shell runs any part of it. Control characters are taken out of the title, so it can't end the escape sequence that sets it. In the POSIX script `shlex` quotes the title, each variable's value and each word of the command. In the batch file `%` is doubled, a word of the command that holds a character `cmd` reads is quoted, the title loses `&`, `|`, `<`, `>` and `^`, and a variable loses its quotes and control characters. A terminal's own command takes the title as one argument, and for tmux, which runs `#(...)` in a name, `#` is doubled. The folder isn't in the script: the recipient reads it from the offer.
  - **The variables.** The script sets the sender's `PATH`, `HOME` and every folder variable TJ reads. A terminal TJ starts gets the variables the sender's own `tj` started with, not those its client added. `terminal::open` also takes out the clients' session markers (`Caller::MARKERS`) and Git's location variables, so neither the terminal nor a tmux server it starts acts as the sender's session.
  - **Outliving the sender.** A command that may be the terminal itself runs in a Unix session of its own, with no output pipe, and is left running; TJ waits 2 seconds to see it fail. On Windows the desktop starts it, with the desktop's variables and outside the job the sender's client runs in. A command that only asks a terminal is TJ's child and has 10 seconds to answer.
  - **Failing after the offer.** When a terminal can't be run or refuses, TJ says so and tries the next. One that doesn't answer in time may have opened the tab, so TJ tries no other. If none opens, the offer waits for `--retry` or `--cancel`.
  - **The user's command.** `[terminal]` holds `command`, a list of words. `{command}` stands for the script's command: alone, it becomes one argument for each word, and inside a longer argument it is quoted for a POSIX shell. A list without it is refused. The reader of `[claude]` and `[lanes]` lets the table through.
- **The recipient.** The tab runs `tj claude --handoff <transfer>` or `tj codex --handoff <transfer>`. The flag is hidden. After the store opens, `launch::Opening::resolve` reads the offer: the worktree, the title, the lane's setting, the assignment as the first prompt, and for `--to` a resume of that session. Claude gets `--model` and `--effort`, and the prompt after `--`. Codex gets `-m` with the newest `gpt-<release>-<family>` its `model/list` offers, `-c model_reasoning_effort=...`, and the prompt as its last argument. While its session opens, the recipient holds a lock on the transfer, `transfers/<id>.lock` in the state folder. A second recipient is refused while that lock is held, and so is a cancel. The item becomes the recipient's once its client has started and recorded its conversation. For a new Claude conversation that is once Claude's history holds it, which TJ checks while Claude runs and as it exits, so a Claude that exits before recording anything leaves the offer waiting. For a resumed one it is once Claude adds to it, since a Claude that refuses its arguments exits too ([#628](https://github.com/tjentic/tjentic/issues/628)). When the history can't be read for ten seconds while Claude runs, the recipient takes the item and TJ says why. For Codex it is when the launch binds the thread, after the tab's Codex exits. Binding a running Codex thread is a gap for stage 6b's wake work. Until then the recipient takes the item at its first wait ([#448](https://github.com/tjentic/tjentic/issues/448) item 9, narrowed by [#483](https://github.com/tjentic/tjentic/issues/483)):
  - a record file beside the lock, `transfers/<id>.holder`, holds one line from the launch that holds it: its process ID, its launch ID, when it recorded itself and the folder its client runs in;
  - `register` accepts the offer for a Codex thread only when the lock is still held, the thread's process runs under that launch's process, and the thread is the launch's first conversation, the earliest thread in that folder since then that is no fork or subagent's and whose rollout carries the launch's label;
  - the check starts a Codex app-server in the `tj mcp` process, so Codex passes `tj mcp` the user's `CODEX_SQLITE_HOME` and `CODEX_CA_CERTIFICATE` as it does `CODEX_HOME`, and the app-server reads the history the screen writes;
  - a thread that fails any of these, such as another session's, a subagent's, a fork's or one a later `/new` starts, takes nothing, and neither does one for an offer that names its recipient;
  - the launch accepts the same transfer again for the thread it binds, which changes nothing.
- **Who may offer and cancel.** The offering client must be the item's own, from a shell too. `--to` must name a saved session of that client, recorded in this worktree and not in one nested in it, that no Claude process has open. The recipient resumes in the folder the session was recorded in, which the offer keeps in `recipient_launches.directory`. Only the sender may cancel.
- **`tj item status ITEM`** prints the owner, each transfer with its state, recipient, lane, model and effort, each wait and each notice's receipt. With `--json`, it prints one object.
- **`tj recover <id>`** finds the session in Claude's history, then Codex's. It refuses a folder that is gone, and a Claude session a live process has open. A Codex thread named on the command line of a running Codex process, as a plain `codex resume <id>` names it, is refused too, naming the process. A resume of a Codex thread that another process writes is refused by the driver's own check, and a session whose TJ wrapper still runs is refused by the store. It reopens through the same `launch::open` as `tj claude` and `tj codex`. `tj recover --all` lists every project's sessions (Tommy, 5 Dec 2026).
- **A handoff with a task or `--retry`** first runs the update check, as a launch does.
- **Not built here:**
  - the GitHub reference before a tracked item's title;
  - refusing a task whose text mentions an item the caller owns, in any of the workflows page's forms. Only the item's exact name in this worktree is refused now;
  - `tj workflow run`'s refusals, which leave with `tj workflow` for #334.

### 2.6 Notices

- **A pull-request notice is a `message` row with receipts,** as core §2.5 says. `domain::delivery` folds into `domain::message`, which the audit found as a second copy.
- **A notice reaches a connected session** without waiting for it to reconnect, for both clients. *For Codex, not until question 2 is answered: [where stage 6b stands](#26-notices).*
- **A delivery records its claim before it contacts the client.** An outcome TJ can't confirm is kept as uncertain, shown by `tj item status`, and never resent blindly, as the workflows page says today. This departs from core §2.5, where a repeat is harmless and `receipts` record only delivered messages: a handoff's assignment isn't harmless twice. The claim and the outcome are each receipt's state in the baseline's `receipts`, claimed, uncertain or delivered, so stage 6b writes them and stage 6a shows them without waiting for each other.
- **Claude:** the monitor plugin's `tj watch` shows the notice.
- **Codex:** before any wake, TJ checks the thread with its own code: that it exists, that it is in the item's worktree, and that the pins match, by the same check as at launch. Which process runs the woken turn, with which plugins, is decided by a spike in stage 6b ([question 2](#9-open-questions)). The options are:
  - Codex's shared daemon, started with TJ's selection;
  - an app-server TJ starts for that wake;
  - holding the notice for the session's next turn, with no wake.

  An open session and a closed one differ, because Codex lets only one process write a thread: while the terminal is open, no other app-server can resume it. The spike covers both cases and keeps today's behaviour for each. A wake never runs on plugins TJ didn't choose. Holding a notice for a closed session drops today's wake, so that choice goes to Tommy, not the spike.

**Where stage 6b stands** ([#360](https://github.com/tjentic/tjentic/issues/360)), in the switch's pull request:

- **Claude:** stage 5a's monitor plugin runs `tj watch`, which shows a notice to a connected session. Each notice's receipt is claimed before TJ contacts the client, and an outcome TJ can't confirm is kept as uncertain.
- **Codex: the notice is held for the session's next turn** (Tommy, 5 Dec 2026, the third option above). The runtime wakes no Codex thread, so each notice stays pending. When the session is next opened through TJ, with `tj recover <id>` or as a handoff's recipient, TJ claims its pending notices and adds them to the session's first prompt. The notice's receipt is `prompted` once Codex has started, or pending again if Codex never started. `tj item status` shows each review notice's receipt. So a notice is never lost and never sent blindly. An open session gets it only when it is next opened, because its screen runs with `--no-daemon` and TJ has no way into a turn in progress. Waking a closed Codex session waits for a signed-in Codex to spike against ([question 2](#9-open-questions)). The plan records that gap.
- **Not built:** folding `domain::delivery` into `domain::message`. It is a refactor of critical code with no change in behaviour, so it waits for the wake's mechanism.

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
  1. Read the record in the folder above the program's `bin`, following a link to the program first. Cargo writes the branch or tag name unencoded, probed on 1.100, so the commit is what follows the last `#` and the name all after `branch=` or `tag=`. A record that can't be read is read again once any update of the install has finished, since Cargo rewrites it as one ends. `InPlace`, `Pinned` and `Untracked` go on, as the table says.
  2. Run `git ls-remote` at the recorded URL for the branch's or tag's full name, or `HEAD`, from `<cache>`, with D2's exact matching, a tag read through its `^{}` line, `GIT_TERMINAL_PROMPT=0`, SSH in batch mode unless you set an SSH command, and a 30-second limit. A missing branch or an unreachable source refuses.
  3. The same commit goes on, if this program names it too; one that doesn't, such as a build step 9 rejected, which the record already names, refuses, unless, once any update of the install has finished, the program on disk names it, which then starts; the refusal comes with the `cargo install --force` that builds it again, since without `--force` Cargo sees nothing new.
  4. On Windows, refuse with the `cargo install` command to run once every `tj` is closed (D10), through `rustup run <channel>` when rustup is there to read the toolchain the source pins, since only rustup's own `cargo` reads `+<channel>` and another may come first on `PATH`, and quoted for PowerShell and `cmd.exe`.
  5. Take `.tj-update.lock` in the install root, beside Cargo's record, waiting and saying so while another `tj` holds it. Then read the record again: a different commit means another `tj` installed it, so this one starts it without building (D8).
  6. Copy the store: `Store::keep_before_update` takes the store's shared lock, opens the store read-write, so SQLite rolls back a write a stopped `tj` left in its journal, writes a `VACUUM INTO` snapshot to a staging file of its own, syncs it, checks its schema, and renames it to `store.sqlite3.<UTC time>.<12 digits of the commit>.bak`. The newest copy of each of the three builds copied last is kept, so an update tried again from one build replaces its own copy instead of pushing out older builds'. A reset's copies name their schema before the time, so pruning never matches them (D7).
  7. When `rustup` answers, fetch only the followed commit into a bare repository of its own under `<cache>/build/`, named with `--git-dir` since `safe.bareRepository=explicit` refuses a bare repository found from the folder, and removed afterwards, so a stopped fetch leaves no lock, and read its `rust-toolchain.toml`. `rustup toolchain install <channel> --profile minimal` provides it. Without rustup, the `cargo` on `PATH` builds, and fails below `rust-version`.
  8. Run `[rustup run <channel>] cargo install --locked --root <root> --git <url> [--branch <name> | --tag <name>] tj` from `<cache>/build`, with `CARGO_TARGET_DIR` and `TMPDIR` under it, without Git's repository variables, so a `tj` started from a Git hook builds a program naming its own commit, and the output in the terminal (D5). No `--force`: Cargo rebuilds when the branch's commit moved and otherwise changes nothing, which step 9 refuses. Ctrl-C reaches Cargo too, and the check says the update stopped; a build that finished anyway counts.
  9. The record must name a new commit, and the new program's `--version` must name it. Then the lock is released and the new build runs the command again with the same arguments, through `exec` on Unix (D9).
- **Refusals** print `tj: <error and its causes>`, then the advice. At a plain shell that is "Nothing started" and that the clients still run on their own, with how to pin this build after a failed build, through the toolchain it was built with (`TJ_TOOLCHAIN`, which `build.rs` reads from `rust-toolchain.toml`). Inside a session, which a client's marker shows until stage 3's `Caller` replaces it, the agent is told to report it and work round nothing.
- **The older runtime stops.** Cargo puts the new `bin/tj` in place by renaming it over the old one, probed here as a new inode. So the old build's runtime finds its program replaced when the new build's first `ensure` greets it, and retires (step 2f), and a reset no longer waits on it. Stage 5a's launch runs `ensure` straight after the check.
- **Wiring.** `cli::update::require_current(state, command, refused)` reads the program, the cache folder, the clock and the markers, and breaks with the exit code to end with. Stages 5a, 5b and 6a call it first in their commands. `tj review` already calls it, before anything else, and a refusal exits 2, a review that didn't finish.
- **The installers,** `install.sh` and `install.ps1`, take `--branch` (default `main`), `--commit` with all 40 digits, since Git fetches a commit only by its full ID, `--path` and `--repository`. They fetch only the commit, into a fresh bare repository named with `--git-dir`, to read its toolchain and `rust-version`, build through `rustup run <channel>` when rustup is there, install rustup's minimal profile when neither rustup nor Cargo is there, run `cargo install --locked --force --root` with Cargo's root named, so Cargo's own `install.root` setting can't put it elsewhere, with the build under `<cache>/build/`, and check that `tj --version` names the commit: the fetched one, or for a branch the one Cargo recorded. Then they add Cargo's `bin` to `PATH` for new shells, as rustup does: `~/.profile`, `~/.bashrc`, `~/.bash_profile` and `~/.bash_login` where they exist, and zsh's `.zshenv` where zsh is installed, or the user's `Path` on Windows; uninstall a uv tool `tjentic`; and fail if another `tj` still comes first. `install.ps1` stops first without the MSVC build tools, naming the `winget` command, puts back the variables it set in the caller's PowerShell, and reads native commands' errors without Windows PowerShell 5.1 ending the script. A Windows install doesn't update itself, so you run `install.ps1` again.
- **CI's `install` job** runs each installer from a fresh clone of the pull request's head on Ubuntu and Windows, with a failing `python` and `python3` first on `PATH`, no `uv`, and empty profiles, then checks in a new shell that `tj --version` names the head. On Ubuntu it then installs from a local bare repository with `--branch`, moves that branch, and checks that `tj review` rebuilds the install with a real `cargo install` and restarts as the new commit. Starting `tj claude` and `tj codex` from it joins the job with stages 5a and 5b.
- **Tests.** `tests/it/update.rs` runs a copy of the built `tj` in a scratch install root whose record follows a local repository, with a stand-in `cargo` and `rustup` first on `PATH`, for self-update's cases that still apply: behind, current, offline, failed build, nothing new, the refusal in a session, the failed copy, two at once, the notices, an ungated command and Windows. `tests/it/store.rs` checks the copies against real `SQLite`. CI's `install` job runs it end to end with a real `cargo install`, a gate of `CI complete` since stage 7 ([CI](#214-ci)).

### 2.8 The store

The [store update design](../store-update/design.md) decides how the store is named, opened, locked and brought to a new schema. Where this section describes one file, a lock held while it is open, or a reset, that design holds instead.

- **Rust's database is `store.sqlite3` in TJ's state folder.** It is one baseline migration under `migrations/`, embedded with `diesel_migrations`.
- **While the schema is in development** (`personal:migrations`):
  - a database from a newer build is refused, naming its version;
  - an older one is reset, keeping a complete and consistent copy beside it, its journal included, and recording a `Report`;
  - a reset never happens while another TJ process has the store open, and no process ever writes to a file that was moved aside. Two processes opening at once take turns;
  - a reset never waits on a process you can't see. The new build stops an older runtime itself, so only sessions you can close remain.

  Tables that Tommy declares stable migrate forward instead. #151 asks him whether, from its step 2i, the whole store does (see #330).
- **An owner change moves its waits.** When an item changes owner, its undecided pull-request waits move to the new owner, as the `pr_owner_changed` trigger does today, whether stage 1 keeps a trigger or a domain rule.
- **The baseline's tables, each with typed columns:**
  - sessions: `sessions`, `launches`, `session_links`, `session_resumes`, `worktree_claims`, which stays as Rust has it until #151's later parts change it by migration;
  - items: `items`, with their titles; `item_requests`, `tracker_references`, `worktree_ids`;
  - handoff: `transfers`, `offers` (today's `terminal_offers`), `recipient_launches`, `lane_decisions`;
  - pull requests: `pr_waits`, `pr_decisions`;
  - messages: `messages`; `receipts`, whose state is each delivery's claim and its outcome, claimed, uncertain or delivered ([notices](#26-notices));
  - `reports`;
  - `trusted_folders`, each folder you trusted for Codex (R14). Its `trusted` column also allows a no, but TJ never reads a no as an answer: it asks again;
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
  - On Windows a runtime that `tj register`, `tj ensure` or `tj watch` started inherited that `tj`'s output pipes, so whatever read their output to its end waited for the runtime. Stage 2b fixed it ([Windows handles](#213-process-groups-and-the-terminal), [#391](https://github.com/tjentic/tjentic/issues/391)).
  - The runtime's socket, lock and log, and the poller's lock, have names of their own, so a runtime of the build from `main`, which serves `workflows.sqlite3` in the same state folder, and this branch's never reach each other or wait on each other's locks.
  - `tj review` takes the pins from Claude's registered tommystandards marketplace, refused unless it comes from tommystandards/marketplace and its manifest is as committed, and accepts only the plugins the clone loads, its dependencies included, each a folder Claude's `installed_plugins.json` records at its pin, as the launcher's lookup did. It doesn't check that its files match the publisher's tree, as the launcher's `PackageTree.verify` did; stage 4's pinned revisions replace both.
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

- **Each changed path gets a subject:** under `designs/` is `Design`; one of the `critical-paths` patterns is `CriticalCode`; `.md` is `Documents`; anything else is `Code`. The rules are read at the base branch's head. *Reversed on 12 Dec 2026 (Tommy): a path is a design only where a `[review] design-paths` pattern matches, with none by default. See the change log and the [workflow docs](../../docs/workflows/README.md).*
- **The settings are one table**, and the old `review` and `review-documents` keys are refused with an error naming it:

  ```toml
  [review]
  code = "dev:review"
  documents = "documentation:review"
  critical-paths = ["src/**", "migrations/**"]
  ```

  This repository's file is the only one with the old keys, checked on 4 Dec 2026. It changes in stage 10, not stage 9, because until the switch every pull request is reviewed by the installed `tj review`, which reads the old keys. Each subject has its own procedure key: `code`, `critical`, `documents` and `design`. A missing `critical` uses `code`'s procedure, because critical code is code. Any other missing key gets TJ's default procedure, never another subject's, so a design is never reviewed as code. The final names and nesting follow the configuration convention (R10).
- **`design:review` would be a tommystandards/design task skill.** Until it exists, this repository sets no `design` key, and designs get TJ's default procedure on L1.
- **Conventions and procedures come from the same revisions as a session's.** `tj review` reads the plugin selection as the review gate's requirement 2 and §2.3 say: the default branch's selection plus what the pull request's branch adds, so a pull request can't drop a plugin to escape its rules. It reads the procedure settings at the base head. It asks the runtime to make sure each pinned revision is on disk ([plugins at their pins](#24-plugins-at-their-pins)), keeps them from being deleted while it reads, and runs the launch's plugin check, refusing on a mismatch. This replaces `review --plugin`, through which Python passed its installs.
- **A mixed pull request:** the second pass follows each present subject's procedure, on that most capable lane.
- **The comment names the subject, lane, model and effort.**

**How stage 9 built it** ([#363](https://github.com/tjentic/tjentic/issues/363)):

- **Subjects.** `domain::review::subject::Subject` is a closed enum, ordered `Design`, `CriticalCode`, `Code`, `Documents`, whose `of(path, critical)` applies the rules above in that order, so a Markdown file a critical pattern matches is critical code, and only the root's `designs/` holds designs. `Subjects` keeps each subject's paths; its `lead()` is the subject with the most capable lane, and `Lane` is ordered so the least lane is the most capable. Every path a change touches counts, a rename's old path included, so moving critical code out of its folder is still reviewed as critical code.
- **Critical paths.** `subject::CriticalPaths` compiles each pattern with the `glob` crate (0.3.4, rust-lang's own, no dependencies, chosen over `globset`, which would add four crates for alternation the convention doesn't need), matched case-sensitively with `*` never crossing a `/`, as the configuration convention says. A pattern `glob` can't read is refused by name. Without the key, no path is critical: the convention's strictest default, every path, would make every Markdown file critical code and leave `documents` unreachable.
- **The settings.** `project::review::settings(worktree, base head)` reads `.tjentic/config.toml` at the base head into `Settings { procedures, critical }`. The `[review]` table is parsed strictly: an unknown key or a wrong type is `ProceduresError::Table`, naming the table's line and that a newer TJ may know the key. `review` as a string and `review-documents` anywhere are `ProceduresError::OldKey { key, replacement, line }`, printed as `.tjentic/config.toml:2: review was replaced by review.code`. A file without the table, or an empty one, is the defaults. `Procedures::of(subject)` gives a subject its own procedure, critical code the code's when it has none, and any other subject none, which is TJ's default.
- **One pass per review, a procedure per part.** `Standards` holds a `Part` for each subject, with its paths and its procedure. The brief lists each part, its paths and which procedure it follows, then each procedure's text once. The comment's header says `Reviewer: claude, \`opus\` at \`xhigh\` (lane L1, for its design).` and `Procedures: design (1 path, lane L1): TJ's default; code (2 paths, lane L4): dev:review.`
- **The selection at the head.** `project::selection::Checkout::proposed` reads both clients' settings in the review's own repository: the base head's as the default branch's, the merge base's as where the branch left, and the head's as the checkout's, then adds the personal layer of the clone `tj review` runs from, as a session there would. The base is the pull request's base branch, which for a stage is `rust-only`, not the repository's default branch, since that is what the pull request merges into.
- **The copies.** `cli::plugins::prepare` calls `plugin::service::prepare` with `Followed` pins, `ipc::link::Copies` through the state folder's runtime and the store's reports, at `Place::Own`, so the review's process holds every copy until it exits. A copy that fails its check is replaced once and then refused, which is the launch's plugin check. The review reads conventions and procedures from the copies' folders with `revisions::Tree`. A Ctrl-C while it waits stops the review before any status. `installs.rs`, `marketplace::Folder` and Claude's registered marketplace go: the marketplace check's trust in the clone's `HEAD`, its git calls without a deadline, `installs::Claude::holds` ignoring scope, and the need for both clients' settings in the clone ([#389](https://github.com/tjentic/tjentic/issues/389)) go with them, and so does every plugin listing that could time out under load ([#405](https://github.com/tjentic/tjentic/issues/405)).
- **GitHub.** `github::token` asks `gh auth token` for the token, with a 30-second limit, and sends none when `gh` has none. A hidden `--github-api` on `review` and `selection` points both at a local API for the tests; only a development build takes it, so an installed `tj` can't be pointed at other pins. `tj selection` reads the pins the same way, from GitHub or as last read, and needs no marketplace for a project that selects nothing.
- **The review's folder** is under TJ's cache folder from `Folders`, `<cache>/reviews/`, so the `dirs` crate goes.
- **Not built here:** reviewing again only what changed, round caps and findings that settle, which [#374](https://github.com/tjentic/tjentic/pull/374) designs for `main`; routing a finding in a later stage's code to that stage ([#398](https://github.com/tjentic/tjentic/issues/398)), which §2.9 doesn't cover.

### 2.10 What goes

| Removed | Why |
| --- | --- |
| `--resume` on `tj claude`, `tj codex` and `tj recover`; `tj recover`'s `--project` | Replaced by `tj recover`'s forms ([R17](#3-decisions)) |
| `lanes.toml`, with its `tier` | `[lanes]` in `config.toml` replaces it; the switch copies any override by hand ([running it](#7-running-it)) |
| `tj workflow`, with `hold` and `release` | Codex only, and redesigned for both clients in #334. Its `status` moves to `tj item status` ([handoff](#25-handoff)). |
| `tj plugins update`, `tj plugins check` | The launch check replaces them (core §3.4) |
| Every flag that names a folder, profile, interpreter, listener, marketplace or directory TJ can find itself: `--state`, `--config`, `--python`, `--claude-profile`, `--codex`, `--listener`, `--profile`, `selection --marketplace`, `selection --directory` and `item create --directory`, which run from that folder instead, `worktree --directory`, and `worktree` itself. `sessions --path` and `--cwd` stay: they name a session's folder, not TJ's own | `main` resolves them ([one entry: who is calling](#21-one-entry-who-is-calling)) |
| The `register` fingerprint, the wait for an older `serve`, the `ensure` fallback, `review --plugin`, the "older TJ" folders, `owner::Host`, `cli/sessions/json.rs`, and the `sessions` subcommands only Python called | Shims, aliases and Python's interface |

**How stage 3 built it** ([#354](https://github.com/tjentic/tjentic/issues/354)):

- **One entry.** `main.rs` parses the arguments first, so a usage error exits 2 before anything is read. It then reads the current folder, finds its Git worktree, if any, and builds a `domain::session::Caller` and a `folders::Folders` once, which it hands to `cli::Cli::run` as a `cli::Invocation`. An error prints as one line, `tj: <message>: <source>: …`, and exits 1.
- **`Caller`** holds the client, the conversation's `Handle` and the worktree's root. `Caller::new` takes a lookup of the markers: `CLAUDE_CODE_SESSION_ID` names a Claude conversation, `CLAUDECODE=1` alone names Claude without one, and `CODEX_THREAD_ID` names a Codex thread. An empty marker counts as unset. A conversation marker that isn't a UUID fails with `CallerError::Conversation`, and Claude's and Codex's markers together with `CallerError::BothClients`, naming both, for every command. `Caller::MARKERS` lists them, for the launchers to remove from each client they start.
- **`Folders`** holds the state, settings and cache folders and both profiles, each read as `Result<&Path, UnknownError>`, whose message names the variable to set. `config::File::new` takes the settings folder. The runtime is started as `tj runtime` and finds the same state folder from the environment it inherits.
- **One client type.** `owner::Host` is gone: `Handle`, `Owner`, `Placement` and the store's rows hold `Client`, whose `as_str` gives the names the store keeps, so stored rows read as before.
- **Who a command acts for.** `register` and `watch` act for the calling session: its client, its conversation, and that client's profile from `Folders`. Only a plain shell passes `--host` and `--thread`, and a flag naming another client or conversation than the caller's is refused. `tj review` reviews with Claude from either client's session without `--host`; a shell names `--host claude`, and `--host codex` is refused, as before.
- **What went** in [what goes](#210-what-goes), each now an unknown argument or command (case 7, in `tests/it/commands.rs`): `--state` and `worktree`; `--claude-profile` and `--codex` on `recover` and `sessions link`, so Codex's history comes from the `codex` on `PATH`, which inherits `CODEX_HOME`; `--profile`, `--device` and `--inode` on `register` and `watch`, and `register --directory`, which runs from the current folder; `--config` on `item` and `review`; `selection --directory` and `--marketplace`, and `item create --directory`; `review --plugin`, with `revisions::Tree::parse`; `recover --resolve` and `--all`; `sessions open`, `bind` and `end` and `cli/sessions/json.rs`, so the remaining `sessions` commands print tables. `--python`, `--listener`, `tj workflow`, `tj plugins` and every `--resume` had no Rust form, and the wait for an older `serve`, the `ensure` fallback and the "older TJ" folders were already gone at `e8199fd`; the case checks each is refused.
- **Until stages 4 and 9:** `tj selection` reads the pins from Claude's registered tommystandards marketplace, as `tj review` does, and `tj review` takes each selected plugin's copy from Claude's `installed_plugins.json` at its pin (`installs::Claude::copy`), refusing, naming each, when one is missing.
- **`tj recover`** lists, and `--search TEXT` searches. From a Git checkout its scope is the project, as before; outside Git it is the current folder and every folder under it, which replaces `--all`. It takes a positional `SESSION_ID` and refuses it, saying this build can't resume yet: stage 6a builds `tj recover <session id or name>` there, in `cli::recover`. The store keeps `open_launch`, `bind_launch` and `end_launch` for the launchers, and the integration tests call them directly. The cases that checked the removed command's own refusals (a missing recorded folder, a Claude or Codex process holding the session, opening in the recorded folder) are ignored, naming 6a, as its acceptance cases.
- **Not built here:** `Driver`'s `start` and `deliver`. Their first implementations, and the types they take, come with stages 5a and 5b and stage 6b; until then the monitor and queue keep `hosts::Transport`.

### 2.11 Native checks

- **The cases that need the real clients run in CI's native jobs,** on Linux and Windows, with the clients at `clients.toml`'s versions, named for `main`'s check names, Native standards delivery, Native session recovery and Native item creation, with each system's suffix, such as `(ubuntu-latest)`, since stage 7 removed the per-name jobs.
- **No Python runs in them.** They start each client in print mode against a loopback model, in a scratch profile, and read what the client sent.

**How stage 2a built it** ([#352](https://github.com/tjentic/tjentic/issues/352)):

- **Where.** The cases are `tests/it/native`, a module of the one integration binary, as `rust:testing` requires, rather than a `tests/native` binary of their own. A submodule per check: `delivery`, `recovery` and `items`. Each case is `#[ignore]`d with its reason, so a plain `cargo test` and the `checks` job skip it, and a native job runs one area: `cargo test --locked --test it -- --ignored native::<area>::`.
- **The harness**, beside the cases:
  - `client::Client` starts Claude with `-p`, `--output-format stream-json` and `--verbose`, and Codex with `exec --json` and `--dangerously-bypass-approvals-and-sandbox`, since a scratch user has no sandbox to give, and reads the conversation's ID from the first event. It refuses a client on `PATH` whose `--version` isn't the pin. Stage 5c added `print_with_tools`, which also serves this build's `tj mcp` to the client as [TJ's tools](#212-tjs-tools) says the launchers do, with Claude's `--allowedTools` naming TJ's two tools.
  - `model::Model` is an HTTP server on loopback. It records every request and answers Claude's Messages, streamed or not, and Codex's Responses. A case can script calls of TJ's tools, by their names as each client sends them (`mcp__tj__<tool>` for Claude, the `mcp__tj` namespace for Codex), and read each result from the next request. Stage 5c replaced stage 2a's one shell call, which its first items case used to run `tj item create`, with these, since its cases now call the tool. It reads only plain bodies: neither client compressed one on 5 Dec 2026, and a compressed one fails the case, naming it.
  - `profile::Profile` is a scratch user in one temporary folder: the home folder, every folder TJ resolves ([one entry](#21-one-entry-who-is-calling)) and both clients' profiles, with Codex's `config.toml` pointing at the model. Its commands drop inherited `ANTHROPIC_`, `CLAUDE`, `CODEX_`, `OPENAI_`, `TJ_`, `GIT_`, `GH_` and `AZURE_DEVOPS_` variables, `GITHUB_TOKEN` and `GITHUB_ENTERPRISE_TOKEN`, so no parent session's markers, Git hook's `GIT_DIR` or tracker credential reaches a case, and find this build's `tj` first on `PATH`. Each runs in a process group of its own, or a job on Windows, for at most two minutes, and whatever it leaves running is ended, so no process it started holds its output open.
- **The first cases** use only what stage 1 built. Later stages replace them with their own:
  - delivery: a client's first request carries the prompt and the project's `AGENTS.md` once. Stages 5a and 5b start the clients through their `Driver` and check the selected plugins at their pins, as [tests](#5-tests) case 1 says.
  - recovery: `tj sessions link` and `show` find a conversation each client held by its ID, with its folder (stage 3 removed `tj recover --resolve`), and `tj recover --json` lists a Claude one from its project. A print-mode Codex thread isn't listed, because Codex's `thread/list` leaves `exec` threads out by default. Stage 6a reopens a session through its `Driver` and lists its interactive Codex threads.
  - items: stage 5c's cases, in [TJ's tools](#212-tjs-tools).
- **CI.** One composite action, `.github/actions/native-cases`, serves every native job:
  - it installs the pinned clients with `npm`, reading the versions from `clients.toml`. On Windows it puts the clients' own `.exe` programs on `PATH` rather than npm's `.cmd` shims, which Windows finds only through a shell. TJ's own lookup has the same limit ([#389](https://github.com/tjentic/tjentic/issues/389), stage 6);
  - it puts programs that fail first on `PATH` as `python`, `python3`, `py` and `uv`, and checks they come first. Each records its use, which fails the job even when the caller ignored the failure, as [tests](#5-tests) case 1 asks;
  - it runs the area and fails when no case ran, so an emptied area can't pass.

  The jobs are in `ci.yml`, one per area with a matrix over both systems, and stage 7's one required check, `CI complete`, needs them all ([CI](#214-ci)), in place of the three per-name jobs that passed only when both systems passed.

### 2.12 TJ's tools

- **`tj mcp` serves TJ's tools to the session that starts it,** over MCP on standard input and output, through `rmcp` ([R5](#3-decisions)): `watch_pull_request`, which waits for the pull request that closes an item, and `create_item`, which creates a tracker item. Their names, descriptions and argument schemas are Python's, so an agent sees the same tools.
- **A tool is the command it stands for.** `watch_pull_request` runs `tj register`'s use case and `create_item` runs `tj item create`'s, in the same process, and answers with the text the command prints. A failure is the tool's answer, marked as an error, so the agent reads why.
- **A wait is for the calling session, never one an argument names.**

**How stage 5c built it** ([#358](https://github.com/tjentic/tjentic/issues/358)):

- **Command.** `tj mcp` is hidden and lives in `cli::mcp`, beside `cli::runtime`, because its tools are `cli`'s own use cases: `Service::register` and `items::Creation::create` return the text `tj register` and `tj item create` print. It exits 1 before serving when it can't tell its client.
- **Which session.**
  - Claude Code 2.1.336 starts its servers in the session's folder with its own environment, plus `CLAUDECODE=1` and `CLAUDE_CODE_SESSION_ID` set to the session's ID, checked on 5 Dec 2026. So a Claude server's `Caller` names the conversation, and `tj mcp` takes no flag. A Claude call's `_meta` is ignored: Claude adds its conversation there only behind a feature flag.
  - A Claude server keeps the conversation it started in. Claude's `/clear` starts a new conversation but restarts only its `ide` server, read from 2.1.336's handler on 5 Dec 2026, so a wait after `/clear` is for the cleared conversation, as Python's `--session` was. See *Not yet built*.
  - Codex passes a server only the variables it is told to, and none of its markers, so its server is `tj mcp --host codex`. Each call's conversation is the `threadId` in the request's `_meta`, as Python read it. A call without one fails with "Codex did not supply the calling thread ID" before anything is recorded.
  - Arguments outside a tool's schema are refused, so a model can't name another session.
- **Folder.** A tool acts on the folder its server runs in. The Codex launcher starts Codex, and so its servers, in the folder [starting a session](#23-starting-a-session)'s step 4 names.
- **What the launchers pass** (stages 5a and 5b), with the server named `tj`, so the tools are `mcp__tj__watch_pull_request` and `mcp__tj__create_item` (Python's server was `tj_watch`):
  - Claude: `--mcp-config` with `command` the running `tj`, `args` `["mcp"]` and `"alwaysLoad": true`, as Python sets them.
  - Codex: `command` and `args` `["mcp", "--host", "codex"]`; `tool_timeout_sec=300`, Python's, because creating an item can wait for another caller's create of the same request, then for each tracker request's own timeout; and `env_vars`: `Folders::VARIABLES`, every variable that decides TJ's folders and the profiles, plus `PATH`, `HOME`, `USERPROFILE`, `TMPDIR`, `TEMP`, `TMP`, `XDG_RUNTIME_DIR`, `GH_CONFIG_DIR`, `GH_TOKEN`, `GITHUB_TOKEN`, `AZURE_DEVOPS_EXT_PAT` and `AZURE_CONFIG_DIR`, and the proxy and certificate variables `gh` and the trackers' requests follow: `HTTPS_PROXY`, `HTTP_PROXY`, `ALL_PROXY` and `NO_PROXY`, in capitals and in lower case, `SSL_CERT_FILE` and `SSL_CERT_DIR`. A runtime the server starts inherits the same environment.
- **Native cases** (`tests/it/native/items`, the Native item creation check). Each client is started as the launchers will start it, and the loopback model calls the tool: `create_item` creates one issue in the `gh` stand-in and the same request again returns the recorded item; on Unix, `watch_pull_request` records a wait for the conversation that called it, which checks Claude's environment and Codex's `_meta` against the real clients.
- **Calls.** Each call runs on tokio's blocking pool and opens the store itself, so the server keeps reading requests while a tool waits on Git, `gh` or a tracker. A runtime that a call starts is waited for on a thread of its own, so a server that lives as long as its session leaves no exited runtime behind as a zombie.
- **Errors.** A tool's error is the command's. A hint asking for something to supply, a tracker or the fields with their values, names it without the command's flags, so it reads the same to a person at the shell and to a model calling the tool. A hint to run another command, such as `tj item resolve` for a create whose outcome is unknown, names that command, which the session runs in its shell.
- **Not yet built.** On Windows, a runtime that `watch_pull_request` starts inherits the server's output, as [#391](https://github.com/tjentic/tjentic/issues/391) says of `tj register`, so a client that reads the server's output to its end waits for the runtime. Stage 5a's launcher of the runtime fixes both. After Claude's `/clear`, `watch_pull_request` records the wait for the cleared conversation, and the new one is refused the `tj watch` it returns, so the new conversation isn't told. The gap is in the [plan](../../plans/migration/PLAN.md#full-control-of-claude-and-codex), for TJ's Claude driver, which owns `/clear`.

### 2.13 Process groups and the terminal

This is core step 2g, with the runtime's environment and its Windows handles. It guarantees:
- every process a session starts is ended when the session ends, however it ends, except the terminal a handoff opens ([§2.5](#25-handoff)), and a process ID the system has since reused is never signalled;
- the interactive client reads the terminal as if started from the shell, and the tab is usable after it exits, also when it crashed in raw mode;
- a signal that arrives while a session is ending never cuts the ending short;
- the runtime takes no session's own variables, and on Windows holds none of its starter's output pipes, so whatever reads that starter's output to its end isn't kept waiting.

**How stage 2b built it** ([#353](https://github.com/tjentic/tjentic/issues/353)):

- **Starting.** `processes::child::Child::start` takes a command and its `Seat`: `Terminal` for the interactive client, `Apart` for the app-server, headless Claude and subagents, which use pipes.
  - On Unix a `Terminal` child leads a process group of its own in TJ's session, through `process-wrap`'s `ProcessGroup`.
  - An `Apart` child leads a session of its own, through `ProcessSession`, so it has no controlling terminal: a prompt it opens `/dev/tty` for, such as an ssh passphrase's, fails at once rather than stopping it where no wait sees. Core says a process group; a session is one too, with its own ID. **Awaiting Tommy's acceptance** (stage 2b, round 4 of its review).
  - On Linux each child gets `SIGTERM` when the thread that started it ends (`PropagateThreadDeath`), so a session process starts its children from its main thread.
  - On Windows each child is in a job of its own, closed on drop and when TJ dies, with `CREATE_NEW_PROCESS_GROUP` for an `Apart` child; a `Terminal` child shares TJ's console group, so it gets Ctrl+C. `process-wrap` can't let a process break away from that job, so a session process connects to the runtime before it starts its client, which starts the runtime outside every job; a runtime a client's `tj` command starts later is the plan's gap.
- **The terminal.** For a `Terminal` child, when TJ has a controlling terminal, `processes::foreground::Foreground` opens `/dev/tty`, whatever standard input is. Every call is `nix`'s safe function, with `SIGTTOU` blocked on the calling thread. On Windows there is nothing to hand over.
  - **Handing over.** When TJ's group holds the foreground, it saves the terminal's settings, hands the child's group the foreground with `tcsetpgrp` and sends it `SIGCONT`, as core's [ending a session](../core.md#the-terminal-process-groups-and-ending-a-session) says. TJ started in the background does so once its shell gives it the foreground.
  - **Taking back.** It takes the foreground back and restores the settings saved at the last hand-over when the child is ended, and when the `Child` is dropped, not as soon as the client exits, so keys pressed while the session ends reach the client's group, not TJ. It touches the terminal only after a hand-over, and while its own group or the child's holds the foreground.
  - **Stops.** TJ waits on a `Terminal` child with `WUNTRACED`. Stopped for reading the terminal while TJ's group holds it, the child gets it. Otherwise, as on Ctrl+Z, TJ takes the terminal back if the child's group holds it and sends `SIGTSTP` to its own process group, so its shell sees the job stop.
  - **Continuing.** Once continued, TJ hands the terminal back if its group holds the foreground, as after `fg`, and otherwise only continues the child, as after `bg`; whenever its group holds the foreground while the child runs, the child gets it. Where no shell watches TJ's group, as in a `tmux` pane, the system discards that `SIGTSTP`, and TJ continues the child at once. While ending, TJ only collects exits, so no stop suspends an ending.
- **Recording.** A session process records each child's `session::Group`, its leader's ID and start time and its Unix session (TJ's for a `Terminal` child, its own for an `Apart` one), in the store's `process_groups` table, under its own `Wrapper`, its ID and start time, and forgets it once ended.
- **Ending.** `processes::ending::end` ends a session's children together, whether each has exited or not, since a client that exits may leave processes it started running in its group. On Unix:
  1. It reads each group's standing, as the next bullet says, and leaves alone any whose ID is another's. It lists each remaining group's descendants, but never a TJ runtime (`tj runtime`), which a client's `tj` command may have started and every session shares, by parent through the process table, from the leader and every process whose group is the leader's ID, with their start times.
  2. It sends `SIGTERM` to every group, then `SIGCONT`, so a stopped member acts on it, and waits up to 5 seconds for the groups to empty, collecting its own children's exits.
  3. It lists the descendants again, sends `SIGKILL` to every group left, and then to each listed descendant still alive with the start time it was listed with.

  Listing before `SIGTERM` as well as before `SIGKILL` reaches a descendant in a session of its own whose parent exits on `SIGTERM` without ending it, which core's listing before `SIGKILL` alone would miss. On Windows it terminates each job.
- **A reused process ID.** Before listing or signalling a group, `Group::standing` reads its leader's start time and the machine's boot time: a leader that started at another time is another process, and a group recorded before the machine last booted is gone, so neither the group nor anything under its ID is listed or signalled. A leader that is gone since the boot leaves a group that may still have members, and that group is signalled while a process with its ID as its group is in the Unix session recorded with it, because POSIX never reuses an ID that still names a process group, and a group's members are all in its session. A wall-clock step can make a live leader look like another process; that leaves its group alone rather than ending it, except a leader that is the session process's own child, not yet collected, whose ID nothing else can hold, so its session's ending always ends it.
- **Killed outright.** The runtime's reaper thread, with a store connection of its own, opened again for each sweep until it opens, ends every recorded group whose owner no longer runs, together, as `Table::end`, and forgets each that ended. A group that can't be read or signalled is logged and kept for the next sweep, and the others go on. An owner whose ID a process that started at another time holds may be alive with the clock stepped, which shifts every start time the process table gives, so only its groups whose leader proves them theirs, `Standing::Led`, are ended, and every other row waits until the ID is free. It sweeps when the runtime starts, whenever a session's connection closes, every 30 seconds and once more as the runtime leaves, so a session killed with `SIGKILL` loses its children within a second of its socket closing plus the 5-second grace, and a runtime started after both were killed sweeps first. On Windows the job ended them, so the sweep kills only a leader that somehow outlived it, by its ID and start time.
- **Signals.** `processes::signals::Endings` takes `SIGHUP`, `SIGTERM` and `SIGINT` through `ctrlc`, which `tj` already uses, as one request to end. Further signals while the session ends change nothing, so the launch's end is always recorded, which [#306](https://github.com/tjentic/tjentic/issues/306)'s failure showed the Python launcher didn't guarantee. On Windows it ignores the console's Ctrl+C, which the client handles. The runtime leaves on the same signals as it does when it retires: it tells its sessions, closes its socket and lets its poller finish its round, which closes the plan's gap that `SIGTERM` left its socket behind.
- **The runtime's environment.** The runtime is shared by every session of a state folder, so it starts with its starter's environment minus the variables that belong to one session: `CLAUDECODE`, every `CLAUDE_CODE_*`, every `CODEX_*` but `CODEX_HOME`, and every `TJ_*`. The user's own, such as `PATH`, `HOME`, `GH_TOKEN` and `GH_CONFIG_DIR`, stay, because the runtime acts for the user; whether a wait records a token of its own stays core step 3's.
- **Windows handles** ([#391](https://github.com/tjentic/tjentic/issues/391)). Every `tj` starts by making its standard input, output and error not inheritable, through `filedescriptor`'s `redirect_stdio`, which puts a duplicate that isn't inheritable in each one's place. It duplicates all three before closing any original, and closes a handle passed as two streams once, as when a parent merges output and errors. A missing handle stays missing. Rust's standard library hands a child only the handles its `Stdio` names, duplicated as inheritable while it holds its lock on starting processes, so a runtime started from a `tj` whose output is a pipe no longer holds that pipe. Other inheritable handles `tj`'s own parent gave it, beyond the standard three, still pass on; only a handle list (`PROC_THREAD_ATTRIBUTE_HANDLE_LIST`) would stop those, and no crate that sets one safely is yet as widely used. `tj watch` and `tj register` can again be read to their end on Windows.
- **Crates,** compared on crates.io on 5 Dec 2026 for Windows handles. The standard library's `CommandExt::inherit_handles` is unstable ([rust-lang/rust#146407](https://github.com/rust-lang/rust/issues/146407)), and its attribute list needs `unsafe`.

  | Crate | Version | Updated | Dependents | Does |
  | --- | --- | --- | --- | --- |
  | `filedescriptor`, chosen | 0.8.3 | Feb 2025, commits Nov 2026 in wezterm | 78 | Swaps a standard handle safely, closing the original |
  | `win-custody` | 0.1.6 | Nov 2026, first release Oct 2026 | 6 | Starts a process with a handle list |
  | `windows-spawn` | 0.1.0 | Aug 2026, one release | 5 | Starts a process with a handle list |
  | `win-handles-sys` | 0.1.1 | Oct 2026 | 4 | Sets a handle's flags |

  The rest needs nothing new: `process-wrap` gains its `propagate-thread-death` feature, and `nix`, now for every Unix rather than Linux alone, its `signal` and `term` features. No `unsafe`.
- **The store.** `process_groups` joins the baseline, whose folder is renamed to `2026-12-05-000000_baseline`, so a store from the earlier baseline is reset, as §2.8 says.
- **Tests.** `tests/it/processes.rs` runs step 2g's cases against dummy clients, with this test binary run again as the session process. The foreground cases, a raw-mode client and one stopped with Ctrl+Z under an interactive `bash`, run in a `tmux` of their own on Unix, in the `checks` job, not a native one, since it needs no client.

### 2.14 CI

- **One check is required.** Every gate of a pull request is a job of `ci.yml`, and one aggregate job is the only check of them a ruleset requires, as github-actions' `required-checks` rule says.
- **The files a pull request changes decide which gates it skips,** never a label or anything else an agent sets, so a change only to documents doesn't wait for the end-to-end jobs on both systems.
- **No check of TJ runs Python.** The docs check does until [question 5](#9-open-questions) is decided, and the workflow lint runs actionlint and zizmor through uv, as tommystandards/github publishes it.

**How stage 7 built it** ([#361](https://github.com/tjentic/tjentic/issues/361)):

- **`CI complete`** is `ci.yml`'s aggregate job. It runs `if: always()`, needs every gate, and fails, with an `::error` naming each gate and its result, unless each succeeded or was skipped because `changes` said the change didn't need it. The gates are `changes`, `checks` on both systems, `workflows`, `item-cases`, the three native areas on both systems, and `install`, stage 8's update check, on both systems.
- **`changes`** skips gates only on a pull request into a branch whose ruleset requires checks, `main` or `rust-only`, since changing a pull request's base doesn't run CI again: a pull request into another branch could move to a protected one with a check that skipped gates for its old base. It lists the files between the head and its merge base with the base branch, without rename detection so a rename lists both paths, and outputs `false` for each native area and `install` only when every file is under `designs/`, `docs/` or `plans/`, or is `README.md` or `VISION.md`, which no build, test or installer reads. Any other file, an empty list or any other event runs every gate. `AGENTS.md` isn't skippable, because `checks` reads it. Moving a pull request from `rust-only` to `main` keeps a check that skipped gates for `rust-only`, which no stage does.
- **The rulesets.** `.github/rulesets/main.json` defines `main`'s ruleset in the form GitHub's ruleset API takes: a pull request, no force push or deletion, the Renovate app's bypass for pull requests, and three required checks, `CI complete`, `Item / Linked item` and `review`. The last two can't be gates: `Item` runs from the default branch under `pull_request_target`, and TJ sets `review`. The live ruleset still requires `main`'s old names, which `main`'s CI reports, and changes at the switch with `gh api -X PUT repos/tjentic/tjentic/rulesets/28365337 --input .github/rulesets/main.json`. `rust-only`'s ruleset needs no change: it requires `checks (ubuntu-latest)` and `checks (windows-latest)`, which `ci.yml` still names.
- **Rulesets hold** is `tests/it/rulesets`, run by the Rulesets workflow on every pull request, on pushes to `main` and `rust-only`, and daily. It keeps `scripts/verify_rulesets.py`'s rules for every public tjentic repository's default branch, reading them through `gh`, and adds one: the ruleset GitHub applies to the branch a run checks, a pull request's base or the pushed branch, must hold everything that branch's definition under `.github/rulesets/` says, where one exists. Arrays match in any order, and keys GitHub adds, such as a rule's defaults, are allowed. A pull request into `rust-only` has no definition to check. It is an ignored case in the integration tests, as the native cases are, because the design keeps one package (§8). It isn't a gate, because another repository's ruleset could fail it.
- **The item check,** `require-item.yml`, reads the `.tjentic/` files with taplo, a Rust TOML toolkit it downloads at a pinned version and digest, after refusing invalid UTF-8 and dropping a byte-order mark, and finds the description's issue links among the `<a>` tags of its HTML with `grep`, keeping each link's rules. No HTML parser runs on the runner without Python or another download, so the fixtures pin the forms GitHub renders: double-quoted attributes with `>` escaped, and links with and without `data-url`. taplo, not the runner's `yq`, because `yq` accepts a repeated key, which TJ's parser refuses, so the gate wouldn't fail closed. `.github/tests/require-item/run.sh` runs the install and the check, taken from the workflow, on fourteen cases with a `gh` stand-in, and `item-cases` runs it in CI.
- **`workflows`** calls tommystandards/github's `check-workflows.yml` at a commit, since it has no release, which runs actionlint and zizmor's pedantic persona ([#412](https://github.com/tjentic/tjentic/issues/412)). zizmor's exceptions are in `.github/zizmor.yml` with their reasons, and on the native action's `npm install` step.
- **Case 3** of [tests](#5-tests) is `tests/it/python`: no Python file, packaging, tool versions or `scripts/` is tracked, and no line under `src/`, `tests/` or `.github/` installs or runs Python or uv, or names `tj-listener`, except the docs check's two lines.
- **`scripts/` is gone,** with the native harness stage 2a replaced, the ruleset scripts this stage replaced, and `verify_self_update.py`, which stage 8's `install` job replaced. `main` keeps them as a reference.
- **Not yet built.**
  - The docs check runs `check-docs` through uv in `checks` on Linux, until question 5 is decided. It stays in `checks`, because `rust-only`'s ruleset requires that job and not `CI complete`.
  - The workflow lint runs actionlint and zizmor through uv inside tommystandards/github's reusable workflow, which publishes them that way.
  - Pushes to `main` and `rust-only` run in a concurrency group per branch and commit, so none cancels another, at the coordinating session's request, where `github-actions:reliability` groups by `github.ref`.

---

## 3. Decisions

| # | Decision | State | Options and why |
| --- | --- | --- | --- |
| R1 | Build on `rust-only`, one pull request per stage, then one merge into `main`: stage 10's pull request, from a branch built on `rust-only` | Decided | **Stages straight to `main`:** rejected, because self-update would ship a half-built switch to you. **One giant pull request:** rejected, because no review covers it in one pass. Given up: the final review's range is large ([risk 5](#4-what-could-go-wrong)). |
| R2 | A new database file and folders, never Python's | Decided | **The same file with a version check (core §2.5):** rejected. Development runs would replace your live data, and rollback would lose it. |
| R3 | The client is read once in `main` and routed through `Driver` | Decided | **Each command reads the environment:** that's how `tj workflow` ignored the resolver. **A separate `Screen` port:** rejected, because it would be scaffolding beside core's `Driver`. |
| R4 | Claude's own copies of selected plugins are turned off with `--settings`'s `enabledPlugins` | Decided: stage 4's spike held on Claude 2.1.337 ([#355](https://github.com/tjentic/tjentic/issues/355)) | **`--setting-sources user`:** also works, but drops the repository's own settings, such as its permissions. **Removing Claude's records:** rejected, because TJ would write Claude's registry. **Refusing while a stale record exists:** the fallback, put to you if the spike fails. |
| R5 | TJ's tools through `rmcp` | Decided | **Hand-written JSON-RPC:** rejected, because the official SDK tracks MCP's changes |
| R6 | `cargo install`, through the installers | Decided | **Release binaries from CI:** faster updates, but they need publishing and signing ([question 3](#9-open-questions)) |
| R7 | The crate becomes `tj` at the repository root in stage 1, before any parallel stage | Decided | **Moving it at the switch:** rejected, because every stage would build on paths that change at the end |
| R8 | `ureq` stays | Decided | **`reqwest` now:** nothing here needs asynchronous HTTP. It waits for step 4a. |
| R9 | A review's lane comes from its subject, by fixed rules | Decided by Tommy, 4 Dec 2026 | **A flag:** rejected for D6's reason. **L4 always:** a typo and a core change got the same review. **The design's Level row:** that means parsing prose. |
| R10 | Every TJ setting follows the configuration convention, [tommystandards/dev#38](https://github.com/tommystandards/dev/issues/38), written before stages 3 and 9. Each repository's `.tjentic/` files change once, at the switch. | Decided by Tommy, 4 Dec 2026 | **Only `[review]` now, the rest later:** every repository's settings would change twice, and stages 3 and 9 would be reshaped. Given up: stages 3 and 9 wait for the convention. |
| R11 | The Python leaves the branch in stage 1. Stages read it on `main` as a reference. | Decided | **Delete it at the end:** every stage would have to keep it building and tested, which shapes the Rust around it, the exact failure this fixes |
| R12 | The `codex` adapter hand-writes wire types for the app-server calls Python makes today: `initialize`, `config/read`, `model/list`, `skills/list`, `hooks/list`, `plugin/installed`, `thread/list`, `thread/read`, `thread/turns/list`, `thread/start`, `thread/resume`, `thread/name/set`, `thread/inject_items` and `turn/start`, in `codex::wire` | Decided | **Generated types (core's `typify` question):** they belong with step 3's full protocol, which core leaves open. Given up: fourteen calls written by hand, replaced at step 3. |
| R14 | In a folder Codex doesn't trust, TJ asks the trust question. A yes is recorded; a no starts Codex with no project selection, and TJ asks again next time. TJ trusts the hooks of the plugins it loaded at their pins. | Decided by Tommy, 4 Dec 2026 | **Refuse the start:** rejected by Tommy. **Start without TJ's plugins, as Python does:** breaks goal 4. **Write Codex's `config.toml`:** TJ never writes a client's own settings. Given up: TJ keeps a trust record beside Codex's. |
| R17 | `tj recover <session id>` is the only way to resume, `--search TEXT` searches, bare `tj recover` lists as today, from the project inside Git or from the current folder down outside it, which replaces `--project`, `--all` keeps listing every project's sessions from any folder, and every `--resume` flag goes. L13's other forms come with #151 after the switch. | Decided by Tommy, as [#151's L13](https://github.com/tjentic/tjentic/pull/151) records; `--all` kept by Tommy, 5 Dec 2026 | **Three routes, as today** (`tj claude --resume`, `tj codex --resume`, `tj recover --resume`): redundant, and two need you to know the client. Given up: the old flags, which are rejected. |
| R16 | A plugin from another marketplace that a repository's settings enable is left out of TJ's selection and named, as a replaced one is, and loads as the client decides, as today. TJ's pins and check cover the `@tommystandards` plugins. | Decided, as the plan's gap row proposed; Tommy can reverse it. For the personal layer, Tommy decided on 6 Dec 2026 that it keeps such a plugin and a Claude session gets its conventions ([#456](https://github.com/tjentic/tjentic/issues/456)). | **Refuse them, as step 2b's rule does:** the repository wouldn't launch, which Python allows today. Given up: a session's other plugins aren't checked against pins. |
| R15 | The plan in [plan: how TJ works once built](#2-plan-how-tj-works-once-built) decides routes and guarantees. Each stage's pull request designs its mechanism within them. | Decided by Tommy, 4 Dec 2026, as for #151 | **Every mechanism here:** the page grew past ten pages, and each review found more stage-level detail. Given up: each stage's pull request carries a design review of its own. |
| R18 | A handoff opens in any terminal: TJ writes a script, and the system opens it in the user's default terminal. Where the sender's own terminal takes a command for a tab, that is tried first. `[terminal] command` in `config.toml` replaces both. With no display, the recipient runs in a detached tmux session. | Decided by Tommy, 23 Dec 2026 ([#505](https://github.com/tjentic/tjentic/issues/505)); built in [#635](https://github.com/tjentic/tjentic/pull/635) | **Kitty alone, as stage 6a built it:** no handoff on Windows. **An adapter for each terminal:** a terminal TJ doesn't know would open nothing. **Refusing with no display:** no handoff over SSH. Given up: most terminals open a window, not a tab beside the sender's, and on Windows TJ can't see a terminal fail after it starts. A handoff is still refused for want of a display in two cases: on Windows over SSH, even with `[terminal] command`, and elsewhere with no display and no tmux, unless that command is set. |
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
| 7 | The install fails and leaves no `tj` | The new `tj` is installed and checked before `uv tool uninstall tjentic`. `command -v tj` is checked in a fresh shell. Between the merge and the install, the Python `tj` sees itself behind and refuses its gated commands. Nothing needs it then: the agent installs the Rust `tj` straight after the merge, from the commit CI tested, before any other pull request needs a review. If that install fails, the rollback runs at once, with Tommy as the gate's owner. |
| 8 | The old runtime keeps running | The switch stops the Python-era runtime for each state folder it ran in, `~/.local/state/tjterm` on this machine, after you close the sessions, and checks no process remains |
| 9 | A reset moves a database other processes still use, or Windows can't rename it | A reset needs the exclusive lock, so no other TJ process holds the database. Python's files are never touched. |

---

## 5. Tests

| Done when | Case | Tier |
| --- | --- | --- |
| 1 | CI on Ubuntu and Windows puts a `python` and `python3` that fail at the front of `PATH`, so any use of Python fails the job, and removes `uv`. It runs the installer from a fresh clone of the pull request's head, with clean profiles. On Linux, `tj claude` and `tj codex` start under `tmux`. On Windows, they start with a stub client first on `PATH` that records its arguments and exits, which exercises the installed entry point, update check, runtime start and launch arguments without a terminal. On both systems, `tests/it`'s `native` module starts each client through its `Driver` with the same arguments in print mode (`claude -p` with stream JSON, `codex exec --json`), and the start message lists the selected plugins at their pins. | CI, native |
| 2 | PR #11's routing cases pass from a Claude session and from a Codex session, each opening its own client, and `tj item status` shows the recipient and lane | Integration, native |
| [#505](https://github.com/tjentic/tjentic/issues/505) | A handoff opens in a real tmux window and in an unknown terminal, by the user's command and with no display, and is refused with no tmux. A title and variables that hold quotes, `%`, `&` or control characters run nothing. | Integration, unit |
| 3 | No `tj-listener` name, no `pyproject.toml`, `uv.lock`, `MANIFEST.in` or `.python-version`, no `*.py` file, and no `python` or `uv` outside the names of the `python` plugin and the replaced `tjentic-python` marketplace, and the CI step that puts the failing `python` and `python3` first, in `src/`, `tests/`, `scripts/` or `.github/`. The docs check moves from `uv tool run` to tommystandards/documentation's own action ([question 5](#9-open-questions)). | CI |
| 4 | A fresh state folder gets a `store.sqlite3` with exactly the baseline's tables, and a `workflows.sqlite3` beside it is never opened or changed | Integration, real SQLite |
| 5 | For both clients: a stale first record for a deleted worktree still loads the pinned revision, a folder changed on disk is replaced from the pin, and a second mismatch refuses the start, naming the plugin | Native, integration |
| 6 | A pull-request event reaches a Claude session and a Codex session on a machine with no Python, on the pinned plugins | Native |
| 7 | Every flag in [what goes](#210-what-goes) is rejected as unknown | Integration |
| 8 | Each removal in [what goes](#210-what-goes) is listed in the switch's pull request with its commit | Review |
| 9 | Each command runs with Claude's real markers and with Codex's, plus each nested case, and gives that client's documented result | Integration, per command |
| 10 | Pull requests changing a design, critical code, other code, documents, and a mix get L1, L2, L4, L4 and the mix's most capable lane. The old keys are refused. | Unit, integration |

Core step 8's "Standards discovery" case applies: the first request's instructions hold each selected publisher's conventions ([starting a session](#23-starting-a-session)). Its "Without TJ" case applies too, and so do steps 2g's and 2h's cases, except the HTTP switch.

Stages 5a and 6a also take these cases from [#435](https://github.com/tjentic/tjentic/issues/435):

| Done when | Case | Stage |
| --- | --- | --- |
| 1 | A `tj claude` session in a repository that selects `python` has every `python` convention, `domain-design` included, in its first request's system prompt, with no skill invocation. So does a `tj handoff` session. | 5a, and 6a for a handoff |
| 2 | A handoff whose work is in another repository starts in that repository's worktree and loads that repository's selection. A control run in an unrelated repository loads none of it. | 6a, once [question 6](#9-open-questions) is settled |
| 1 | Only if [question 7](#9-open-questions) is yes: a native Claude subagent's first request holds the conventions too. | 5a |
| [#456](https://github.com/tjentic/tjentic/issues/456) | In a clone whose personal layer names a plugin from another marketplace that Claude has installed, a `tj claude` session's first request holds that plugin's conventions beside the project's, and `tj review`'s comment never names it. A clone with no personal layer is unchanged. | 5a |

---

## 6. Delivery

Each stage is a pull request into `rust-only`, except stage 10, which goes into `main`. It links its sub-issue of #330, which holds its acceptance cases, taken from [tests](#5-tests) and the core design, and the modules it owns. It updates the docs for what it ships, passes CI and a clean `tj review`, and is merged as a merge commit, so a revert is one commit. The lanes follow `agent:lanes` and `AGENTS.md`: every stage is L3, because each designs its own mechanism ([R15](#3-decisions)) in the critical core.

The order guarantees:
- **A stage starts only after every stage that builds what its cases run.** A stage that finds a missing dependency stops and says so, instead of building it.
- **Each stage leaves `rust-only` building, with CI green.**
- **Each command's stage runs [tests](#5-tests) case 9 for it,** and the stage that removes a thing runs the case that checks it's gone.

| Stage | Builds | After | Hours | State |
| --- | --- | --- | --- | --- |
| 1 | Layout and store: rename to `tj`, move to the root, delete the Python package, its tests and packaging, `AGENTS.md`'s instructions for them, and [the store](#28-the-store) | the accepted design | 5 | Built, [PR #367](https://github.com/tjentic/tjentic/pull/367) |
| 2a | The native test harness and its CI jobs, under `main`'s native check names | 1 | 3 | Built, [PR #403](https://github.com/tjentic/tjentic/pull/403) |
| 2b | Step 2g, process groups and the terminal, and the runtime's inherited environment and Windows handles | 1, 2a, [#306](https://github.com/tjentic/tjentic/issues/306) | 3 | Built in [#407](https://github.com/tjentic/tjentic/pull/407), finished in this switch's pull request |
| 3 | Command module and resolver ([one entry](#21-one-entry-who-is-calling), [one port](#22-one-port-two-clients)), and [what goes](#210-what-goes) | 1, #38 | 4 | Built, [PR #408](https://github.com/tjentic/tjentic/pull/408) |
| 4 | [Plugins at their pins](#24-plugins-at-their-pins), starting with the R4 spike | 1 | 5 | Built in [#397](https://github.com/tjentic/tjentic/pull/397), finished in this switch's pull request |
| 5a | `tj claude`, its conventions, `tj watch` and the monitor plugin | 2a, 2b, 3, 4, 5c, 8 | 4 | Built in this switch's pull request |
| 5b | `tj codex`, starting with [#97](https://github.com/tjentic/tjentic/issues/97)'s audit of the Python Codex launcher, then question 4's spike | 2a, 2b, 3, 4, 5c, 8 | 5 | Built in [#427](https://github.com/tjentic/tjentic/pull/427), finished in this switch's pull request |
| 5c | `tj mcp` | 1, 3 | 2 | Built in [#417](https://github.com/tjentic/tjentic/pull/417), finished in this switch's pull request |
| 6a | [Handoff](#25-handoff), `tj item status` and `tj recover <id>` | 5a, 5b | 5 | Built in this switch's pull request |
| 6b | [Notices](#26-notices), starting with the wake spike | 5a, 5b | 4 | Built in this switch's pull request, holding Codex's notices for the next turn; the wake waits on question 2 |
| 7 | The ruleset, self-update and item checks without Python, under `main`'s names, and the docs check | 2a, 8 | 4 | Built in [#418](https://github.com/tjentic/tjentic/pull/418), finished in this switch's pull request |
| 8 | [Install and self-update](#27-install-and-self-update) | 1 | 3 | Built in [#404](https://github.com/tjentic/tjentic/pull/404), finished in this switch's pull request |
| 9 | [Review lanes](#29-review-lanes), with the settings file left as it is | 3, 4, 8, #38 | 3 | Built in [#422](https://github.com/tjentic/tjentic/pull/422), finished in this switch's pull request |
| 10 | The switch: every setting on the configuration convention, the docs and the notes in other designs, and your machine ([running it](#7-running-it)) | all | 4 | Built in this switch's pull request, except running it, which is yours |

Stage 10's settings change can't merge into `rust-only` first, because every pull request into `rust-only` is reviewed by the installed Python `tj review`, which reads the old keys at its base. So stage 10 goes into `main`, and any fix after stage 9 goes into it.

Stage 10 also opens one pull request in each repository whose `.tjentic/` files change, merged right after the switch. `require-item.yml` reads both layouts until the last of them merges, then a follow-up removes the old reading, as `personal:replacements` asks of a consumer released separately.

[tommystandards/dev#38](https://github.com/tommystandards/dev/issues/38) is written alongside stages 1, 2, 4 and 8. The longest chain is 1, 2a, 2b, 5b, 6a, 10: about 25 hours end to end, plus any wait for #38. Up to four sessions run at once.

**One pull request for the rest** (Tommy, 5 Dec 2026). Stages 1, 2a and 3 merged into `rust-only` as above. Ten separate stage pull requests, each with its own `tj review` rounds and up to ten agents at once, had cost about half of Tommy's monthly plan without finishing the switch. So the remaining stages are delivered as one pull request into `main`, built by one agent on one branch from `rust-only`: the open stage branches (2b, 4, 5a, 5b, 5c, 7, 8 and 9, and the sync of `main` into `rust-only`) are merged in, never rebased, and the rest are built after them in order (5a verified, 5b wired in, 9, 6a, 6b, 10), with `tj review` only at the end, for at most two rounds. Each stage's decisions stay listed in that pull request for Tommy.

---

## 7. Running it

- **Before the switch:** your installed Python `tj` keeps working on `~/.local/state/tjterm`. Development runs use scratch folders, as `AGENTS.md` says.
- **Lane overrides:** Rust never reads `lanes.toml` (done-when 4). Yours, the only install, holds exactly Rust's default ladder for L1 to L6, checked on 4 Dec 2026. The switch checks it again and copies any difference into `[lanes]` by hand. Stage 10 updates `docs/workflows/README.md`, which still describes `lanes.toml` and `tier`.
- **The switch guarantees:**
  - your sessions are closed first, and reopened after with `tj recover`;
  - the old runtime is stopped first, and no Python-era process remains;
  - you're never without a working `tj`. The Rust `tj` is installed straight after the merge, from the commit CI built and tested, and checked by its commit and by `command -v tj` in a fresh shell, before anything else needs a review. The uv-installed `tj` goes only then. If the install still fails, the rollback runs at once, with you as the gate's owner, because the Python `tj` then refuses its gated commands;
  - the other repositories' settings and `require-item.yml` move in the same cutover;
  - one Claude and one Codex session are proven before you're handed back.
- **The rollback guarantees:**
  - it runs while the Rust `tj` can still review. It reverts in the reverse order of the switch, so each revert passes the gate. If the Rust review is what broke, the reverts go to you as the gate's owner;
  - afterwards `tj` follows `main` again and keeps updating, and Python's folders were never touched.

The steps, on Linux, which is your only install. Each needs the previous one to have worked.

**The switch:**

1. Before the merge, close every Claude and Codex tab TJ opened. Note each session's ID with `tj recover` first.
2. Stop the Python runtime and listener: `pkill -f tj-listener`. Then check that `pgrep -fa 'tj-listener|tjentic'` lists nothing.
3. Compare `~/.config/tjentic/lanes.toml` with what `tj lanes` prints. Copy any difference into `[lanes]` in `~/.config/tjentic/config.toml`.
4. Apply `main`'s new ruleset, so `CI complete` is the required check:

   ```sh
   gh api -X PUT repos/tjentic/tjentic/rulesets/28365337 --input .github/rulesets/main.json
   ```

   Then merge the pull request as a merge commit.
   Straight after it, merge [tommystandards/design#25](https://github.com/tommystandards/design/pull/25) and [tommystandards/dev#48](https://github.com/tommystandards/dev/pull/48), which move those repositories' `review-documents` into `[review]`. The Rust `tj review` refuses the old key there until they merge. No other repository's `.tjentic/` changes, and `require-item.yml` reads `items`, which keeps its place.
5. Install the Rust `tj` from the merge commit CI built and tested: `./install.sh --commit <merge commit>`, from a clone at that commit. Then, in a fresh shell, check that `command -v tj` is Cargo's `bin` folder and that `tj --version` names the commit. The installer removes the uv-installed `tj` only after that check. Then run `./install.sh` once more, so `tj` follows `main`.
6. Reopen one Claude session and one Codex session with `tj recover <id>`. Then check that each lists the selected plugins at their pins with `tj selection`.

**The rollback:**

1. Close every TJ tab, then stop the Rust runtime: `pkill -f 'tj runtime$'`.
2. Revert the switch's merge commit with a pull request, which the Rust `tj review` still reviews. Revert tommystandards/design#25 and tommystandards/dev#48 too, since the Python `tj` reads only `review-documents`. If the Rust review is what broke, merge the revert yourself, as the gate's owner.
3. Put the old ruleset back, with the required checks it had before step 4.
4. Reinstall the Python `tj` from the reverted `main`, the way it was installed before. Python's state in `~/.local/state/tjterm` was never touched, so it continues where it stopped.

---

## 8. Checklist answers

**`rust:design-checklist`**
- **Crates:** one package, `tj`, at the root (core §2.1).
- **Modules:**
  - **New:** `claude` and `codex` (the `Driver` adapters), `cli::mcp` (`rmcp`; stage 5c placed it in `cli`, [TJ's tools](#212-tjs-tools)), `terminal` (any terminal, for a handoff's recipient), `update` (install record, `ls-remote` and rebuild), `migrations/`, `tests/it/native`.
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
  - `terminal::TabError`: `Run`, `Unconfirmed`, `Start` and `Refused`, each naming the terminal, with `system::MissingError`, `template::ParseError`, `script::WriteError` and `config::TerminalError`;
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
  | `sha2` | 0.11.3 | 30 Nov | 28,208 | `ring`'s digest (2,384), which brings a C build for one hash |
  | `dunce` | 1.0.5 | 4 Aug 2024, stable | 941 | `normpath` (68), and a hand-written strip of `\\?\` that must know when the short form is safe |

  For R18, compared on crates.io on 24 Dec 2026, with no crate added:
  - **Quoting for a POSIX shell:** `shlex` 2.0.1 (927 dependents), which TJ has. `shell-words` (969) quotes text, not a path's raw bytes.
  - **Finding a program, and a Unix session of its own:** `which` and `process-wrap`, which TJ has.
  - **Opening a script in the default terminal:** no crate found. `open` (1,469) and `opener` (162) open a file with its default program, which on Linux isn't a terminal.
  - **Quoting for a batch file:** by hand in `terminal::script`, tested by running `cmd`. A search for batch, `cmd.exe` and Windows shell quoting on 25 Dec 2026 found one crate, `winquote` 0.1.1 (no dependents). It refuses `%`, which a path may hold, and quotes only a command's arguments, not a title or a variable's value.
  - **Finding the sender's parent processes:** `sysinfo`, which TJ has.
- **Tests:** as in [tests](#5-tests). Unit tests sit beside the code. `tests/it` holds a module per area. Its `native` module needs the pinned clients and runs only in its CI jobs ([native checks](#211-native-checks)).
- **Toolchain:** the package is renamed and moved in stage 1. The edition is unchanged. The pin and `rust-version` moved to 1.100.1 and 1.100 on `main` (#381), which came in with the sync of `main` into `rust-only`. The CI gate loses its Python jobs. No `unsafe`.

**`python:design-checklist`:** doesn't apply, because the change deletes the Python.

---

## 9. Open questions

- [x] **1. R4:** does `--settings` turn off a project's `enabledPlugins` on Claude 2.1.332? Yes, on 2.1.337: it keeps the project's other settings, and `--plugin-dir` then loads TJ's copy as `<plugin>@inline` ([#355](https://github.com/tjentic/tjentic/issues/355)).
- [ ] **2. The Codex wake:** which process runs a woken Codex turn on TJ's plugins, for an open and for a closed session ([notices](#26-notices))? Until it is answered, a notice is held for the session's next turn (Tommy, 5 Dec 2026). (owner: a spike, once Tommy has a signed-in Codex to run it against)
- [ ] **3. Release binaries** for faster updates. (owner: Tommy, after the switch)
- [x] **4. Codex loading:** does Codex 0.172.0 load TJ's copies through an inline `-c marketplaces={…}` under TJ's own marketplace name, from what source, and only the generation TJ names? Does it take a folder's trust and a hook's trust through `-c`, and developer instructions from a file? Answered by stage 5b's spike ([#357](https://github.com/tjentic/tjentic/issues/357)): a declared marketplace makes Codex replace TJ's folders and Codex can't be told a generation, so TJ declares none and gives each copy a marketplace name of its own (§2.4); a folder's and a hook's trust work as inline tables, not dotted keys; and Codex has no file route that adds to its own instructions without TJ writing into `CODEX_HOME`, so text too long for the command line is refused. `-c developer_instructions` replaces the user's own text, so TJ joins them. The fallback wasn't needed.
- [ ] **5. The docs check:** tommystandards/documentation has no action for it. If it has none by stage 7, does TJ wait for one or drop the check until it exists? (owner: Tommy, at stage 7)
- [ ] **6. A handoff into another repository:** how does a handoff name the repository it changes ([#435](https://github.com/tjentic/tjentic/issues/435))? (owner: stage 6a)
- [ ] **7. Conventions for subagents:** a native Claude subagent gets none unless TJ passes them with `--append-subagent-system-prompt-file`, which adds the selection's size to each one, about 36k tokens here. Pass them? (owner: Tommy, before stage 5a)

---

## 10. Change log

<details>
<summary>Change log</summary>

- 19 Dec 2026: the marketplace is renamed from `tjentic` to `tommystandards` (Tommy, 19 Dec 2026, [#546](https://github.com/tjentic/tjentic/issues/546)), and `tjentic` joins the replaced marketplaces. §2.4's plugins enabled at the user level, which is marked, and the plugin identities elsewhere on this page give the new name.
- 12 Dec 2026: TJ and the standards are separate (Tommy, 12 Dec 2026, [#500](https://github.com/tjentic/tjentic/pull/500)), which reverses parts of §2.3, §2.4 and §2.9, each marked where it stands. TJ adds no `design` or `personal` to a selection and requires no plugin, so an empty selection reads no marketplace, and a folder not admitted loads none. A review's `Design` subject is a path a `[review] design-paths` pattern matches, none by default, in place of the fixed `designs/` folder, and a `design` or `critical` procedure without its paths is refused. The rules are in the [workflow docs](../../docs/workflows/README.md) and the [project-standards docs](../../docs/project-standards/README.md); the [review gate](../review-gate/design.md)'s change log has the same row. Awaiting Tommy's acceptance with the pull request.
- 10 Dec 2026: the marketplace read stops when the launch is asked to end, [#479](https://github.com/tjentic/tjentic/issues/479): its request gives up at once, not at its 20-second timeout, and a stopped read is an error of its own that uses no last read and records no `Report` (§2.4).
- 10 Dec 2026: only a handoff recipient's first conversation takes the item, [#483](https://github.com/tjentic/tjentic/issues/483): a subagent, a fork or a later `/new` thread, and a claim whose lock is gone, take nothing (§2.5).
- 9 Dec 2026: the launch behaviour the switch dropped, [#448](https://github.com/tjentic/tjentic/issues/448), in nine parts:
  - the client loses Git's location variables (§2.3 step 4);
  - a folder Git can't identify, as with corrupt worktree metadata, refuses the start, and only "not a Git repository" counts as outside Git;
  - Codex's app-servers keep the user's `CODEX_*` settings and lose only the session markers (§2.3);
  - `tj recover` refuses a Codex thread a plain `codex resume` holds (§2.5);
  - a blank `tj handoff` task or `--next` is refused;
  - a Codex start refused for a command line too long records its `Report`, from the driver;
  - a launch stops on Ctrl+C while it waits for plugins or the trust answer, though the marketplace read before them keeps its own timeout ([#479](https://github.com/tjentic/tjentic/issues/479));
  - `ensure`, `register`, `watch`, `selection`, `handoff` and `review` reach the runtime before they open the store, the last three only when a socket says one may be running; other commands that open the store don't yet ([#480](https://github.com/tjentic/tjentic/issues/480));
  - a Codex recipient takes its handed-off item when it first registers a wait (§2.5).
- 8 Dec 2026: `main`'s changes during the freeze, [#439](https://github.com/tjentic/tjentic/pull/439), [#457](https://github.com/tjentic/tjentic/pull/457) and [#461](https://github.com/tjentic/tjentic/pull/461), merged in and mapped to the Rust `tj` (§2.3): a personal plugin from another marketplace is kept and named, a Claude session takes its conventions from Claude's install, a convention name that would break its tag is refused, and CRLF reads as published.
- 6 Dec 2026: a second exception to the freeze, which Tommy approved: the Python `tj` gives a Claude session the conventions of the clone's personal plugins, from any marketplace, which Tommy decided for the personal layer that day; stage 5a takes its [acceptance case](#5-tests) ([#456](https://github.com/tjentic/tjentic/issues/456)).
- 5 Dec 2026: round 2's fixes, as Tommy chose: a launch asked to end before its client starts exits 143 without starting it; a Claude recipient takes the item once Claude records the conversation; `--to` resumes in the session's own folder of this worktree; a session's held notices are claimed in one statement; launches name the installed `tj`, not one an update replaced. Session names on Codex and on resume are #447.
- 5 Dec 2026: round 1 of the review and the Rust standards audit: a handoff recipient takes the item once its client starts and holds the transfer while it opens; `--to` names a saved session in the worktree; the Codex driver has an error per operation; a sweep's orphans, a review's procedure plugin and item creation's steps are decided in the domain; the waits move to `sqlite::waits`.
- 5 Dec 2026: stage 9 records how it built review lanes (§2.9): `Subject` and `CriticalPaths` with the `glob` crate, no critical path by default, the strict `[review]` table refusing the old keys by line, one pass with a procedure per part, the selection read at the base, merge base and head, and the copies held through `prepare`, which retires `installs.rs`.
- 5 Dec 2026: stage 6b holds a Codex notice for the session's next turn, its first prompt when next opened through TJ, as Tommy chose that day; waking a closed Codex session waits for question 2 (§2.6); stage 10 moves this repository to the `[review]` table, rewrites the docs for the Rust `tj`, and writes the switch and rollback steps (§7).
- 5 Dec 2026: stage 6a records how it built handoff, `tj item status` and `tj recover <id>` (§2.5): the rules in `domain::item::handoff`, one write per offer, a Kitty tab running `tj claude --handoff` or `tj codex --handoff`, and the item moving to the recipient once its conversation is known.
- 5 Dec 2026: `tj recover --all` stays, listing every project's recoverable sessions from any folder; only `--project` goes (R17, Tommy, 5 Dec 2026).
- 5 Dec 2026: stage 5b records how it built `tj codex` (§2.3): the audit and the spike on #357, question 4 answered, trust asked and kept by TJ, other copies off, TJ's hooks trusted, the feature switches on, the user's instructions joined with TJ's, the resume's writer check and binding after exit.
- 5 Dec 2026: stage 5a records how it built `tj claude` (§2.3): the `Driver` port's `start`, `admits` and `bind`, the session service in `cli::launch`, Claude's arguments, the monitor plugin per build, and the choices awaiting Tommy.
- 5 Dec 2026: stage 7 records how it built CI (§2.14): one required check, `CI complete`, which a change only to documents passes without the native and install jobs; `main`'s ruleset defined in the repository and checked by Rulesets hold, now Rust; the item check with taplo; and `scripts/` removed.
- 5 Dec 2026: stage 8 records how it built the installers and the update check (§2.7): Cargo's `.crates2.json` is the install record, a program no record lists runs in place silently, the lock sits in Cargo's root, the toolchain comes from the followed commit through rustup, `tj review` runs the check now, and the update replacing the program is what retires the old runtime.
- 5 Dec 2026: stage 5c records how it built `tj mcp` (§2.12): its tools are `register`'s and `item create`'s use cases, Claude's session comes from its servers' environment and Codex's from each call's `_meta`, and what the launchers pass; the native harness (§2.11) scripts TJ's tools instead of a shell call; a wait after Claude's `/clear` is a gap for the Claude driver.
- 5 Dec 2026: stage 3 records how it built the command module and resolver (§2.10): `Caller`, `Folders` and `Invocation`, one client type, the removals, `tj recover`'s interim forms and what waits for stages 4, 6a and 9.
- 5 Dec 2026: stage 4 records how it built plugins at their pins (§2.4): R4 holds on Claude 2.1.337, TJ loads `personal` in every session (Tommy), and Codex copies get one marketplace name each, after question 4's spike. A session holds the store open while it uses its copies, a new copy's number is above any left on disk, and only an unreachable GitHub falls back to the last read.
- 5 Dec 2026: stage 2b records how it built step 2g (§2.13): children in process groups or jobs, the terminal's foreground, groups recorded under their session process and swept by the runtime, ending signals that can't cut an ending short, the runtime's environment without one session's variables, and standard handles that Windows children don't inherit. It lists descendants before `SIGTERM` as well as before `SIGKILL`. After review, it ends a session's groups after a client exits normally too, takes the terminal back and stops TJ as a job when the client is stopped, leaves a group alone when its leader's ID is another's or it predates the last boot, and sweeps dead sessions' groups together, row by row.
- 5 Dec 2026: stage 2a records how it built the native checks (§2.11): `tests/it/native`, ignored outside its CI jobs, with a loopback model and scratch profiles, and its jobs under `main`'s check names on both systems.
- 5 Dec 2026: one exception to the freeze, which Tommy approved: the Python `tj` puts the selected conventions in Claude's system prompt until stage 5a ([#435](https://github.com/tjentic/tjentic/issues/435)). Stages 5a and 6a take its [acceptance cases](#5-tests), and questions 6 and 7 are open.
- 4 Dec 2026: stage 1 records how it built the store (§2.8), and the Codex cases stage 6b brings back: lock-file turns, a `VACUUM INTO` copy before an in-place reset, `STRICT` tables and the folded tables; stopping an older runtime before a reset and the Codex wake's check are left to later stages, named there.
- 4 Dec 2026: review lanes by kind and the nested `[review]` table added, at Tommy's request.
- 4 Dec 2026: Python leaves the branch first. `Driver` replaces `Screen`. Codex loading keeps Python's inline tables. The wake and the installer are designed, the store lists every table, and the stages are split.
- 4 Dec 2026: `tj recover` takes only the L13 forms the switch needs; core's at-least-once delivery and plugin disabling are marked; a declined Codex trust starts without the selection and asks again; `lanes.toml` goes, copied by hand; native tests are a module of `tests/it`; stages show their state.
- 4 Dec 2026: `tj recover` takes #151's L13 forms, search included; the delivery claim's departure from core §2.5 is marked and its columns join the baseline; other marketplaces' plugins aren't turned off on Codex threads, marked against core §3.2; a failed install after the merge rolls back at once.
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

Not verified: the format of `.crates2.json`, and `cargo install`'s time on Windows. Code read at `f2ac792` on 4 Dec 2026.
