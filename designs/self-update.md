# tj updates itself before a session

| Fact | Value |
| --- | --- |
| Status | Built in [#175](https://github.com/tjentic/tjentic/pull/175), 2 Dec 2026. Accepted by Tommy the same day, with [D4](#4-decisions) decided: refuse while the source can't be reached. On 3 Dec 2026 [core step 2f](core.md#step-2f-tokio-and-the-runtime) replaced the hand-over ([D12](#4-decisions)): `serve` became `tj-listener runtime`, which retires when a session finds its program replaced, so the update writes no `pr-listener.handover` and the sections below that describe it are history. |
| Item | [#61](https://github.com/tjentic/tjentic/issues/61) |
| Behaviour approved | Tommy, 1 Dec 2026: an installed `tj` that is behind updates itself first, and refuses to start, saying why, when it can't ([plan](../plans/migration/PLAN.md#core-rebuild)) |
| Scope | The Python launcher in `src/tjentic`, which starts every session until [step 8](core.md#68-step-8-cutover-to-one-tj) of the core, and the PR listener's `serve` loop |
| Code read | `main` at `8ec272b`, 1 Dec 2026 |

### In 30 seconds

- Before any command that starts a session or writes plugin settings, `tj` compares the commit it was built from with the commit its source's branch names now. It reads the first from the install's own record and the second with `git ls-remote`, which took 0.5 to 0.7 seconds here.
- If it is behind, `tj` copies the workflow database, has uv rebuild it from the branch with its build folders under `~/.cache`, checks the new commit, and replaces itself with the new build, which starts the session. A build took 30 seconds when only TJ's code changed and 158 seconds from cold. A PR listener still running the old build hands over to the new one when the update asks it to.
- If it can't check or can't update, `tj` starts nothing and says why and what to do. A person at a plain shell is also told that `claude` and `codex` still run on their own; an agent is told to report it instead. That covers being offline, a failed build, a build that changed nothing, an install uv doesn't manage, and Windows.
- A checkout run in place starts as it is. A build installed from a folder or a wheel, or pinned to a commit, starts with a one-line notice, because none follows a branch.
- Tests never reach a real install, cache or database: pytest runs an editable install, which is never checked, and the tests pass in a fake install, a local bare repository for GitHub and a fake `uv`.

---

## 1. The problem

| Problem | Effect | Fixed by |
| --- | --- | --- |
| An installed `tj` stays at the commit it was built from until someone reinstalls it | On 30 Nov 2026 a `tj` built before [`0f3f7cf`](https://github.com/tjentic/tjentic/commit/0f3f7cf) installed `rust@tjentic-project` beside `rust@tjentic`, and agents checked step 2a against stale rules ([plan](../plans/migration/PLAN.md#step-2a-lanes-and-clients)). On 1 Dec 2026 the installed `tj` here was at `f2cfe3e` while `main` was at `8ec272b`. | Checking before every session and updating first ([the plan](#3-the-plan)) |
| Nothing tells you the build is old | Every session looks the same whichever build starts it | Starting nothing on a build that can't be checked or updated ([what tj prints](#5-what-tj-prints)) |

The obvious shortcuts fail:

- **A note asking people or agents to reinstall** is the kind of fix the [principles](../AGENTS.md#principles) rule out: a mistake TJ could prevent is TJ's to prevent.
- **Comparing version numbers** can't work: the package's version is always `0.0.0`, and nothing is released.
- **Updating in the background for next time** leaves the session in front of you on the stale build, which is the failure itself.

---

## 2. The boundary

| Inside | Outside | Talks to |
| --- | --- | --- |
| The check and the update in the Python launcher, for the commands in [2.1](#21-commands-that-check-first) | The Rust session commands, `tj-listener codex` from step 3 and `tj-listener claude` from step 6. Each gets the same check, in Rust, in the step that adds it. | `git ls-remote`, for the source's current commit |
| A checked copy of the workflow database before each update | The runtime's own upgrade handshake, which [step 2f](core.md#step-2f-tokio-and-the-runtime) builds from `serve` | `uv tool upgrade`, which builds and installs |
| The PR listener's `serve` handing over to the new build when the update asks it to | Keeping plugins current, which is [step 4a](core.md#step-4a-live-updates) | The install's [PEP 610](https://peps.python.org/pep-0610/) record, `direct_url.json` |
| The install guide, which moves to a Git install, and the `verify_native_*` scripts, which refuse a tracking `tj` | Updating Claude Code or Codex, which `clients.toml` pins | The workflow database file |
| Tests | Prebuilt wheels, which would make an update take seconds ([open questions](#9-open-questions)) | |

### 2.1 Commands that check first

| Command | Checks first | Why |
| --- | --- | --- |
| `tj claude`, `tj codex` | Yes | Each starts a session |
| `tj recover --resume` | Yes | It resumes a session |
| `tj handoff` with a task, `--retry` or `--to` | Yes | It works out and opens the recipient's launch, so an old build would launch it with old settings |
| `tj workflow`, apart from `status` | Yes | Each operation but `status` can start Codex for a check or an assignment |
| `tj plugins update`, apart from `--dry-run` | Yes | It writes the clients' plugin installs, which is what the stale build got wrong on 30 Nov |
| `tj handoff --accept` or `--cancel`, `tj workflow status`, `tj recover` searches, `tj sessions`, `tj item`, `tj watch`, `tj plugins check`, `--dry-run`, `--help`, `--version` | No | None starts a session or writes plugin settings. Some read history through a short-lived `codex app-server`. `tj watch` runs inside a session, where a build would stall it. |

The PR listener's wake-up check, `python -m tjentic.watch.preflight`, isn't gated either: it reads a thread that is already open.

---

## 3. The plan

Each step runs before the command does anything else, so nothing is half-started when the check refuses.

| Step | What `tj` does | Why |
| --- | --- | --- |
| 1. Read this build | `cli.main` reads `direct_url.json` from the `tjentic` distribution's metadata and sorts the install into one of the kinds in [D3](#4-decisions). Only an install that follows a branch or tag goes on; the others start as D3 says. | uv and pip write this record for every install from Git, a folder or an archive. Here it holds `https://github.com/tjentic/tjentic.git`, `requested_revision` `main` and `commit_id` `f2cfe3e…`. |
| 2. Read the source | Runs `git ls-remote` for `refs/heads/<rev>` and `refs/tags/<rev>` (`HEAD` when no revision was recorded) at the recorded URL. It runs from the cache folder, with `GIT_TERMINAL_PROMPT=0` and a 30-second limit. When none of `GIT_SSH_COMMAND`, `GIT_SSH` and Git's `core.sshCommand` is set, it also sets `GIT_SSH_COMMAND=ssh -o BatchMode=yes`, and step 7 gives uv the same environment, so both fetch the same way. | The same URL and transport uv installs from, any Git host, no login ([D2](#4-decisions)). The neutral folder keeps the checkout you're in from changing how Git reads the URL. |
| 3. Stop if current | If the source names this build's commit, the command goes on | The common case costs one `git ls-remote` |
| 4. Check it can update | Refuses on Windows, without a `uv-receipt.toml` in the install's environment, or without `uv` on `PATH` | Each is a case where the update would fail part-way or touch the wrong install ([D5 and D10](#4-decisions)) |
| 5. Wait for the update lock | Takes `tjentic-update.lock` in the install's environment folder. If another `tj` holds it, prints that it is waiting and blocks. Then reads `direct_url.json` again: if another `tj` has already installed a different commit, skips to step 9 with no build. | The lock belongs to the install being replaced, so every `tj` that could replace it shares it, whatever state folder each one uses ([D8](#4-decisions)) |
| 6. Copy the database | Copies the database the command would use, found as `cli` finds it (`tjentic/`, or the older `tjterm/`), to `workflows.sqlite3.<UTC time>.<commit>.bak`, and keeps the three newest such copies | Once uv installs, any `tj` can run the new build, which may replace or change the data ([D7](#4-decisions)) |
| 7. Update | Runs `uv tool upgrade --reinstall-package tjentic tjentic` from the cache folder, with the output shown in the terminal ([D5](#4-decisions)) | uv builds before it touches the install, so a failed build leaves the old one working |
| 8. Check the result | Reads `direct_url.json` again. If the commit hasn't changed, refuses. | uv exits 0 and says "Nothing to upgrade" even when it reinstalls, so its output can't tell success from no change |
| 9. Start the new build | Writes `pr-listener.handover` in the state folder, beside `pr-listener.lock`. Then releases the update lock and replaces the process with the new build's `tj`, with the same arguments. | The running process holds the old code in memory, and new modules would load from the new build, so the command must run again in a fresh process ([D9](#4-decisions)) |

The new build runs the check again. If `main` moved during the build, it updates once more. Each extra round needs another merge during a build, so in practice there is at most one.

**The PR listener hands over.** A `tj-listener serve` started by the old build would otherwise run until its waits end, and sessions on the new build keep adding waits, so it might never end. It also holds a database connection opened before the new build replaced it. So `serve` records the path it was started from and its start time. While it sleeps between rounds, it looks for `pr-listener.handover` every second. A request written after it started makes it delete the request, release its lock, start `serve` from the recorded path, which now holds the new build, and exit. It ignores and deletes an older request, so a request left when no listener ran can't make a later one restart itself.

Only the update writes the request. A program file replaced any other way, such as a contributor's `uv tool install --force .` or a pinned rollback, leaves `serve` running, as it does today. Otherwise a development build would restart against your real state folder and replace the real database with no copy taken.

---

## 4. Decisions

| Decision | Status | Chosen |
| --- | --- | --- |
| D1. What "behind" means | Decided | The commit in the install's record differs from the commit its recorded branch or tag names now |
| D2. Where the latest commit is read | Decided | `git ls-remote` at the recorded URL |
| D3. Installs that don't follow a branch | Decided | A checkout run in place starts silently. A folder, wheel or pinned install starts with a notice. |
| D4. When the source can't be reached | Decided (Tommy, 2 Dec 2026) | Refuse, as approved, and narrow step 2h's "Offline start" case |
| D5. How the update runs | Decided | `uv tool upgrade --reinstall-package tjentic tjentic`, with `TMPDIR` and `CARGO_TARGET_DIR` under the cache folder |
| D6. How long a build may take | Decided | No cut-off. `tj` says how long it usually takes, and Ctrl-C stops it. |
| D7. The database copy | Decided | A checked copy before uv runs, named for its time and the build that wrote the data. Three are kept. |
| D8. Two `tj` at once | Decided | A lock in the install's environment folder, then a second look at the installed commit |
| D9. Starting the new build | Decided | `os.execv` of the new `tj` with the same arguments |
| D10. Windows | Decided until checked natively | Refuse, with the command to run |
| D11. Where the code lives | Decided | The Python launcher, until step 8 moves it into Rust |
| D12. The running PR listener | Decided | `serve` hands over to the new build when the update asks it to |

<details>
<summary>D1. What "behind" means</summary>

| Option | Chosen | Rejected because |
| --- | --- | --- |
| **The recorded commit differs from the branch's current commit** | Yes | |
| Version numbers | | Always `0.0.0`; nothing is released |
| The build's age | | A day-old build can be current and an hour-old one behind |
| Ancestry, from GitHub's compare API | | It needs a login or a rate-limited API. It adds nothing on `main`, which a ruleset protects from force-pushes, so a different commit is a newer one. |
| Follow a branch that moves only after a check passes, not `main` | | #61 asks for `main`, and nothing would move that branch except a person |

Given up: agents merge their own pull requests, so a regression that passes CI reaches your next session at once. #42 is one: `main` now refuses `tj recover --resume` for some saved sessions. That is why the first install of a build with this check waits for #42 ([running it](#8-running-it)), and why the rollback is a pinned install.

</details>

<details>
<summary>D2. Where the latest commit is read</summary>

| Option | Chosen | Rejected because |
| --- | --- | --- |
| **`git ls-remote` at the URL in the install's record** | Yes. 0.54, 0.71 and 0.66 seconds in three runs here. | |
| GitHub's REST API without a login | | 60 requests an hour per address, and GitHub only |
| `gh api` | | Needs a login, and GitHub only |
| A cached answer, reused for some minutes | | Saves half a second but adds a state file and a window in which a stale build starts |

The URL comes from the install's record, written when it was installed, never from the repository the command runs in.

`git ls-remote` matches the end of a name, so `main` also matches `refs/heads/feature/main`. `tj` therefore asks for the two full names and keeps only the lines that match exactly. An annotated tag is read through its `^{}` line, the commit it points to. A branch wins over a tag of the same name. A source with neither is refused ([what tj prints](#5-what-tj-prints)).

</details>

<details>
<summary>D3. Installs that don't follow a branch</summary>

| Install, as its record shows it | `tj` does | Why |
| --- | --- | --- |
| Git, with a branch, a tag or no revision | Checks and updates | The normal install, which the install guide will give |
| Git, pinned to a commit (`requested_revision` is a prefix of `commit_id`) | Starts, with a notice | You chose that build, for example to roll back ([running it](#8-running-it)) |
| A folder, installed in place (`dir_info.editable`) | Starts, silently | `uv run tj` in a checkout, and pytest, run that checkout's code, which is what a contributor wants |
| A folder copied at install, or a wheel or archive | Starts, with a notice | It has no branch to follow. CI's native jobs install a wheel this way. |
| No record | Starts, with a notice | An install from a package index, which TJentic doesn't publish to |

Refusing a folder install was rejected: [contributors test an installed build](../AGENTS.md#verify-a-contribution) by installing from their checkout with scratch profiles. The notice says, every time, that the build isn't kept current.

</details>

<details>
<summary>D4. When the source can't be reached</summary>

Tommy chose to refuse on 2 Dec 2026. The conflict it settles: #61's acceptance, which he approved, says `tj` refuses when it is offline. The [core design](core.md#step-2h-http-on-tokio-the-marketplace-at-launch-and-plugin-revisions)'s step 2h, also approved, has an "Offline start" case: with GitHub unreachable, a session starts on the marketplace commit TJ last read. With this check in front, that case can't pass.

| Option | What happens offline | Trade-off |
| --- | --- | --- |
| **Refuse, and narrow step 2h's case (chosen)** | Nothing starts until GitHub answers. Step 2h's case becomes: the marketplace read fails while `tj`'s own check passed, for example when GitHub's API is down but Git isn't. | Simple, and no stale build ever starts. Work here runs through pull requests, which need GitHub anyway. You lose sessions during a GitHub outage. |
| Start a build a check found current recently | `tj` records each check that found its build current. Offline, it starts that build, with a notice, if the record is under 12 hours old. Step 2h's case stays as written. | Sessions keep working through a short outage. A build up to 12 hours stale can start, and there's one more state file. |
| Start with a warning | Any build starts offline | A stale build starts, which is the failure this change exists to stop. Not offered. |

Both clients need the network for every turn, so an offline session can do little either way.

</details>

<details>
<summary>D5. How the update runs</summary>

`tj` runs `uv tool upgrade --reinstall-package tjentic tjentic`, from the cache folder, with this environment added to its own:

| Variable | Value | Why |
| --- | --- | --- |
| `UV_TOOL_DIR` | The folder above the running install's environment | uv upgrades exactly the install that is running, whatever the shell's settings say |
| `TMPDIR` | `<cache>/tjentic/build/tmp` | On this machine `/tmp` is a small tmpfs with a per-user quota. A Rust build there fills it and breaks every shell. |
| `CARGO_TARGET_DIR` | `<cache>/tjentic/build/target` | Dependencies compile once and later builds reuse them. Measured with `uv build` on 12 cores: 158 seconds from cold, 30 seconds with only TJ's crate changed. The folder held 455 MB after one build. |

`<cache>` is `$XDG_CACHE_HOME`, or `~/.cache` when it is unset. A new `folders.cache` reads it from the environment passed in, as `folders.state` does. Running from the cache folder keeps a `uv.toml` or `[tool.uv]` in the checkout you're in from changing the build.

`--reinstall-package tjentic` refreshes and rebuilds `tjentic` alone, the tool's only package. A probe with a throwaway tool, installed from a local bare repository at `main` and moved three times, picked up each new commit with this flag. It did the same with no flag at all, but the flag makes the rebuild certain. The `--reinstall` the item suggested also forces a refresh of the build backends on every update.

The build still depends on PyPI. Every source build resolves `setuptools>=77` and `setuptools-rust>=1.12`, unpinned, and uv's cached index answer is fresh only briefly. So a new backend release reaches the next update, and a PyPI outage most likely fails it; the second wasn't probed. CI runs only on pull requests and pushes to `main`, so a backend release that breaks the build can break updates before any CI run shows it. The refusal names the pinned install, which keeps you working until it is fixed.

| Option | Chosen | Rejected because |
| --- | --- | --- |
| **uv rebuilds `tjentic` from the source** | Yes | |
| `--reinstall` | | Re-resolves the build backends from PyPI on every update |
| Pin `setuptools` and `setuptools-rust` exactly, or pass build constraints | | Nothing would move the pins: Renovate isn't installed on this repository. `uv tool upgrade` takes no build constraints; `uv tool install` does, but the constraints would come from the old build and hold back the new source's own requirements. |
| Prebuilt wheels from CI | Deferred | It needs a publishing workflow and a place to host each build. Kept as an [open question](#9-open-questions). |
| Refuse with the command to run | | You would type the command each time, which the update exists to avoid |
| Leave `TMPDIR` and `CARGO_TARGET_DIR` alone | | The build lands in `/tmp`, and every build starts cold |

Given up: the cache folder grows when dependencies change. It holds only disposable data, as the XDG cache folder should, so clearing it costs one cold build. A machine with rustup downloads toolchain 1.95.0 for the first build, as `tj/rust-toolchain.toml` asks.

</details>

<details>
<summary>D6. How long a build may take</summary>

`tj` prints that an update usually takes about 30 seconds, and up to 3 minutes for a first build, then streams the build.

| Option | Chosen | Rejected because |
| --- | --- | --- |
| **No cut-off; Ctrl-C stops it** | Yes | |
| Stop uv after a limit, such as 15 minutes | | uv builds first and then installs in under a second. A stop that lands in the install can leave the install half-written. A person watching the tab can stop a stuck build. In a `tj handoff`, the agent's own command limit applies already. |

A stopped update starts nothing, and the next gated command tries again.

</details>

<details>
<summary>D7. The database copy</summary>

Before uv runs, `tj` copies the database with SQLite's `VACUUM INTO`, as the Rust store's `DatabaseFile::preserve` does before a schema replacement. `VACUUM INTO` reads one committed snapshot, so a concurrent writer can't tear it. `tj` writes the copy as `.partial`, syncs it, opens it to check that `user_version` matches the source, and renames it to `workflows.sqlite3.<time>.<commit>.bak`. `<time>` is UTC, such as `20261201T143005Z`, passed in from the entry point. `<commit>` is the first 12 characters of the running build's commit.

The names sort by time, so `tj` deletes all but the three newest names of that shape. It never deletes the store's own `workflows.sqlite3.vN.bak` copies. With no database yet, there is nothing to copy.

| Option | Chosen | Rejected because |
| --- | --- | --- |
| **A copy before every update, named for its time and the build that wrote the data** | Yes | |
| Only the store's copy before a schema replacement | | A new build can change rows without a new schema version, and that copy doesn't say which build wrote it |
| A copy after uv installs, before the new build starts | | By then another tab or a session's helper can already have run the new build |
| Keep every copy | | One per merge to `main`, several a day. Three cover a bad build found a couple of merges later; the database is 0.5 MB today. |
| The Rust store makes the copy, through a new `tj-listener` command | | It reuses `preserve`, but adds a command for a step 8 removes anyway |

A copy that fails stops the update and starts nothing, so an update never runs without a restore point. The copy lives in `tjentic.workflows.store`, beside the Python code that already opens the database.

Given up: the copy is of the database this command would use. A tracking install run with a scratch `XDG_STATE_HOME` updates the shared install but copies the scratch database. The real database still gets the store's own copy before any schema replacement.

</details>

<details>
<summary>D8. Two <code>tj</code> at once</summary>

| Option | Chosen | Rejected because |
| --- | --- | --- |
| **A lock file in the install's environment folder, held from the second look until the new build starts** | Yes | |
| A lock in the state folder | | Two `tj` with different state folders would replace one install without sharing it |
| Rely on uv's own lock on the tools folder | | uv serialises the two upgrades, but the second rebuilds anyway, and replaces files under the session the first just started |
| Refuse the second `tj` while the first updates | | You'd have to start the second tab again |

The lock waits with a blocking `flock`. Windows refuses before it locks ([D10](#4-decisions)), so it never needs a waiting lock. The operating system releases the lock when its process ends, even on a crash. uv recreates a tool's environment only when its Python changes, and that would delete a held lock file. Given up: two `tj` starting during that rare rebuild can both build.

</details>

<details>
<summary>D9. Starting the new build</summary>

`tj` replaces itself with `os.execv` on the new build's `tj` script, which `cli.main` finds in the folder `sysconfig.get_path("scripts")` names, as `listener_path` finds `tj-listener`. The arguments are the same as the original command. The process ID, the terminal and the process group stay the same, so the session starts in the same tab like any other. The review confirmed the script has an absolute shebang and that uv swaps in new files rather than writing over the old ones.

| Option | Chosen | Rejected because |
| --- | --- | --- |
| **Replace the process** | Yes | |
| Go on in the same process | | It holds the old modules in memory, and any module it imports later would come from the new build |
| Run the new build as a child and pass on its exit code | | Two processes for one session, and a second Python waiting in each tab |

</details>

<details>
<summary>D10 to D12. Windows, where the code lives, the running PR listener</summary>

| Decision | Options | Chosen, and why | Given up |
| --- | --- | --- | --- |
| D10. Windows | Update in place; update from a helper that waits for `tj` to exit; refuse with the command | **Refuse with the command**, to run from a plain shell once every `tj` and `tj-listener` is closed. Windows can't replace a running program, and `tj.exe` and often `tj-listener.exe serve` run during the update, so uv would fail part-way. A helper is a second program to build and test for one platform no one uses yet. | Windows doesn't update itself until a native Windows check shows it can ([open questions](#9-open-questions)) |
| D11. Where the code lives | Python launcher; a new `tj-listener` command the launcher calls | **The Python launcher.** Python starts every session until step 8, the process that must replace itself is Python's, and the standard library reads the record and copies the database. A Rust command would be replaced by uv while it runs the update. | Step 8 rewrites it in Rust with the rest of the launcher, and steps 3 and 6 add the check to the Rust session commands. The build's pull request adds both to the plan. |
| D12. The running PR listener | Leave it to step 2f; the updater stops whatever holds `pr-listener.lock`; `serve` hands over whenever its program file is replaced; `serve` hands over when the update asks | **`serve` hands over when the update asks.** Left alone, it may never retire, since new sessions keep adding waits. Stopping it from Python needs its process ID, which nothing records, and a different way per platform. Handing over on any replacement, the file-identity check step 2f designs for the runtime, would also restart a contributor's development build against the real database. | The old `serve` runs against the replaced database until its current round and any delivery in progress finish. A tracking `tj` run with a scratch `XDG_STATE_HOME` writes its request into the scratch folder, so the real listener keeps the old code until its waits end; the `verify_native_*` refusal closes the likeliest route to that. One small Rust change rides in this pull request. |

</details>

---

## 5. What `tj` prints

Everything goes to standard error. The command shown is the one you ran. A refusal exits with status 1, as every `tj` error does, and starts nothing.

Who reads a refusal depends on where the command ran, which `Host.current` tells from the environment:

- **At a plain shell,** a person ran it. Every refusal while a build is behind ends with `claude and codex still run on their own.`, and a failed build names the pinned install below.
- **Inside a Claude or Codex session,** managed or not, an agent ran the command, such as `tj handoff` or `tj workflow`. The refusal ends with `Report this to the user. Don't start claude or codex directly or reinstall tj to get round it.` instead. Starting a client directly would be a delegation with no lane, and pinning would stop updates quietly: both are mistakes TJ prevents.

| When | `tj` prints |
| --- | --- |
| Behind, updating | `tj: this build (f2cfe3e) is behind main at https://github.com/tjentic/tjentic.git (8ec272b). Updating before tj claude starts; this usually takes about 30 seconds, up to 3 minutes for a first build.` |
| Updated | `tj: updated to 8ec272b. Starting tj claude.` |
| Waiting for another `tj` | `tj: another tj is updating this install. Waiting for it to finish.` |
| The source can't be reached | `tj: can't tell whether this build (f2cfe3e) is current: git ls-remote https://github.com/tjentic/tjentic.git failed: <git's message>. Nothing started, because an old build must not run. Check the network, then run tj claude again.` |
| The branch is gone | `tj: https://github.com/tjentic/tjentic.git has no branch or tag named main, which this build follows. Nothing started. Install tj again from a branch that exists.` |
| `git` or `uv` missing | `tj: can't update this build (f2cfe3e) to 8ec272b: uv isn't on PATH. Nothing started.` |
| The build failed | `tj: the update from f2cfe3e to 8ec272b failed: uv exited with status 2; its output is above. f2cfe3e is still installed, and nothing started. Run tj claude again once the cause is fixed, or keep this build with: uv tool install --force 'git+https://github.com/tjentic/tjentic.git@f2cfe3e…'` (the full commit; at a plain shell only) |
| Stopped with Ctrl-C | `tj: the update from f2cfe3e to 8ec272b was stopped. Nothing started; tj claude tries again.` |
| uv changed nothing | `tj: uv finished, but tj is still at f2cfe3e instead of 8ec272b. Nothing started.` |
| The copy failed | `tj: can't copy the workflow database before updating: <reason>. Nothing started, and the database is as this build left it.` |
| The record can't be read | `tj: can't read how tj was installed: <reason>. Nothing started.` |
| The hand-over request can't be written, after uv installed | A warning that the PR listener keeps the old build until its waits end, with the `pkill` from [rollback](#8-running-it) to restart it. Then the command starts on the new build: refusing would not help, since the next run finds the build current and never asks again. |
| Not a uv tool | `tj: this build (f2cfe3e) is behind 8ec272b, but uv tool didn't install it, so tj can't update it. Nothing started. Install it with: uv tool install git+https://github.com/tjentic/tjentic.git@main` |
| Windows | `tj: this build (f2cfe3e) is behind 8ec272b, and Windows can't replace tj while it runs. Nothing started. Close every tj and tj-listener, then run: uv tool upgrade --reinstall-package tjentic tjentic` |
| Folder, wheel or no record | `tj: this build was installed from <path or URL>, so it isn't kept up to date. Install from https://github.com/tjentic/tjentic.git to keep it current.` Then the command starts. |
| Pinned | `tj: this build is pinned to f2cfe3e, so it isn't updated. Install from main to follow it again.` Then the command starts. |

---

## 6. What could go wrong

| Risk | What is done about it |
| --- | --- |
| A broken build on your machine stops every session | Causes outside TJ's code: PyPI or crates.io down during a build that needs them, a bad `setuptools` release, a toolchain download. Each fails the update, and nothing starts through `tj` until it is fixed. At a plain shell, the refusal names the pinned install that keeps the current build, and says the clients still run on their own. Required CI builds the same source on every pull request, so a cause in the source shows there first; a new backend release can break updates before any CI run ([D5](#4-decisions)). |
| An agent works round a refusal | Inside a session, the refusal tells the agent to report to the user and names neither the clients nor the pinned install ([what tj prints](#5-what-tj-prints)) |
| A regression on `main` reaches the next session at once | Agents merge their own pull requests. Rollback is the pinned install in [running it](#8-running-it). Following a branch that moves only after a check was rejected in D1. |
| Load on GitHub | One `git ls-remote` per gated command, a few dozen a day. Cold builds also download crates from crates.io. |
| Nobody else hears of a refusal | The person who ran the command sees it. Nothing else depends on a session starting. |
| Callers that install `tj` differently | CI's native jobs install a wheel, so they get the notice and no update. The `verify_native_*` scripts find `tj` on `PATH`, which on a developer's machine can be the real tracking install. They will refuse one, so a scratch run can't update the real install. |
| An agent's `tj handoff` builds inside its command | The agent's tool shows the build and may hit its own time limit. A killed update starts nothing, and the next command retries it. |
| Sessions already open see the new build | Their own Python process keeps the old code, but helpers they start afterwards, such as `tj-listener register`, run the new build. A changed argument fails with an error and writes no data; restarting the session fixes it. The runtime's protocol number in [step 2f](core.md#step-2f-tokio-and-the-runtime) ends this. |
| A PR listener on the old build reads a replaced database | `serve` hands over once its current round and any delivery in progress finish ([section 3](#3-the-plan)). The new build replaces the database on its first open, under the store's replace lock. |
| A development build restarts the listener against real data | Only the update asks `serve` to hand over, so a contributor's install over the real one changes nothing until a command runs it, as today |
| An install interrupted part-way | uv builds first and installs in under a second, so only an interrupt in that second can leave a half-written install. Then `tj` may not start at all, and `uv tool install --force git+https://github.com/tjentic/tjentic.git@main` repairs it. Not verified: whether uv's install is atomic. |
| A new build damages the data | The copy from [D7](#4-decisions) is taken before uv runs, and the store's own `.vN.bak` copy before any schema replacement. Pruning keeps three and never touches a `.vN.bak`. |
| Updating again and again | Each round needs a new merge during the build. The check after uv ([section 3](#3-the-plan), step 8) refuses an update that installs nothing new, so a stale uv cache can't loop. |
| The wrong install updated | `UV_TOOL_DIR` names the running install's folder. A checkout run in place is never updated. |
| Git asks for a password or passphrase | `GIT_TERMINAL_PROMPT=0` and SSH in batch mode make `git` fail instead, which is a refusal |
| Tests reach real data | [The tests](#7-the-tests) say how each layer is kept off it |

---

## 7. The tests

**How tests stay off real data.**

- pytest runs the checkout's editable install, which D3 never checks, so no test that reaches `cli.main` updates anything by accident.
- The tests that exercise the check pass in their own `Installation`: `cli.main` takes it as a keyword argument, as it already takes `codex_command`, and reads the real one only when none is given. The tests also pass in the clock and the function that replaces the process.
- The fake install is a dist-info folder holding a `direct_url.json`, an environment folder with a `uv-receipt.toml`, and a scripts folder. Its source is a local bare repository reached by a `file://` URL, so `git` never touches the network. `--disable-socket` doesn't cover subprocesses, so this matters.
- A fake `uv` script first on the test's `PATH` records its arguments and environment, then rewrites the record to the source's new commit, or fails, as each case needs. Stand-in `claude` and `codex` scripts on the same `PATH` record any start, so a test that wrongly reaches a client fails instead of starting a real one.
- The autouse `private_state` fixture also sets `XDG_CACHE_HOME`, `UV_TOOL_DIR` and `UV_TOOL_BIN_DIR` to scratch folders.

The tests mirror the modules: `tests/update/test_installation.py`, `test_git.py`, `test_uv.py` and `test_check.py`, the copy in `tests/test_store.py`, the commands in `tests/test_cli.py`, and the hand-over in the Rust integration binary's `tests/it/dispatch.rs`.

| Case | Passes when | Test |
| --- | --- | --- |
| Behind, updates, then starts | With the install at A and the source's `main` at B, `tj claude` runs `uv tool upgrade --reinstall-package tjentic tjentic` once, from the scratch cache. `TMPDIR` and `CARGO_TARGET_DIR` are under the scratch cache, and `UV_TOOL_DIR` names the install. The process is replaced by the install's `tj claude` with the same arguments, and the stand-in client never ran. | `test_check.py::test_behind_install_updates_before_the_session` |
| Current, starts at once | With the install at B, uv never runs and the command goes on | `test_check.py::test_current_install_starts_without_updating` |
| Offline | With the source missing, the command refuses with the "can't tell" message and status 1, and neither uv nor the client runs | `test_check.py::test_unreachable_source_refuses` |
| Build fails | With uv failing, the command refuses naming both commits, uv's status and the pinned install. Nothing starts, and the install is still at A. | `test_check.py::test_failed_build_refuses` |
| uv changed nothing | With uv exiting 0 and leaving A, the command refuses | `test_check.py::test_unchanged_install_refuses` |
| Copy before the update | When uv runs, a `.bak` named for the passed-in time and A already exists with the database's rows and `user_version`. After a fourth update, only the three newest remain, and a `.v3.bak` is untouched. | `test_store.py::test_database_is_copied_before_an_update` |
| The older state folder | With the database in `tjterm/` and no `tjentic/`, the copy is of `tjterm/workflows.sqlite3` | `test_store.py::test_copy_finds_the_older_state_folder` |
| Copy fails | With the state folder read-only, the command refuses and uv never runs | `test_check.py::test_failed_copy_refuses` |
| Two at once | Two launches against one behind install, in two processes with different state folders, run uv once. The second replaces itself without a build. | `test_check.py::test_concurrent_launches_build_once` |
| Exact branch | A source holding `refs/heads/feature/main` at C and `refs/heads/main` at B compares against B. An annotated tag compares against its commit. | `test_git.py::test_revision_is_matched_exactly` |
| Installs that don't follow a branch | Editable: no `git` and no notice. A folder, a wheel or a pinned commit: the notice, then the command starts. | `test_installation.py::test_untracked_installs_start` |
| Not a uv tool | A Git install with no receipt, behind its source, refuses with the install command | `test_check.py::test_install_without_receipt_refuses` |
| Windows | On Windows CI, a behind install refuses with the command, and uv never runs | `test_check.py::test_windows_refuses_with_the_command` |
| Which commands check | Every command in [2.1](#21-commands-that-check-first) marked "yes", given a behind install, reaches uv before its own work. Every one marked "no" never reads the source. | `test_cli.py::test_session_commands_check_for_updates` |
| Hand-over | A sleeping `serve`, started from a copy of `tj-listener` with a wait pending, exits within two seconds of a new file replacing the copy and a hand-over request appearing. A `serve` from the new file then holds `pr-listener.lock`. | `dispatch.rs::serve_hands_over_when_asked` |
| No request, no hand-over | Replacing the copy without a request leaves the first `serve` running; a request older than its start is deleted and ignored | `dispatch.rs::serve_stays_without_a_request` |
| The update asks | After an update, `pr-listener.handover` exists in the state folder, and the update never took `pr-listener.lock` | `test_check.py::test_update_asks_the_listener_to_hand_over` |
| Refusal inside a session | With a session's variable set, a failed build's refusal tells the agent to report it and names neither the clients nor the pinned install | `test_check.py::test_refusal_in_a_session_names_no_workaround` |
| Scripts refuse a tracking `tj` | `verify_native_startup.py` and its siblings stop with an error when the `tj` on `PATH` is a Git install that follows a branch | By hand, recorded in the pull request: the scripts aren't importable from the tests |
| Installed, end to end | On Linux, with scratch `HOME`, `XDG_*`, `UV_TOOL_DIR` and `UV_TOOL_BIN_DIR`: a real `uv tool install` from a local clone at A, then a commit B on its `main`. The installed `tj claude`, with a stand-in `claude` on `PATH`, builds and installs B, copies the database and starts the stand-in from build B. | `scripts/verify_self_update.py`, run by hand and recorded in the pull request |

Without the change, every automated case fails on `main` today: the command starts on the old build, nothing calls uv, and `serve` runs on.

---

## 8. Running it

**Prerequisites.** `git`, `uv`, `cargo` and a C compiler on `PATH`, which a Git install already needs. `tj` is installed with `uv tool install git+https://github.com/tjentic/tjentic.git@main`. The install guide changes from `uv tool install .` to this command in the build's pull request, and says that a folder install isn't kept current.

| Step | Where | Who |
| --- | --- | --- |
| 1. Merge the build's pull request | GitHub | The agent, once the checks pass |
| 2. Install a build that has the check, once, by hand | Tommy's machine, after [#42](https://github.com/tjentic/tjentic/issues/42) merges | Tommy says when. The installed build has no check, so it can't update itself into one. It waits for #42 because `main` now refuses `tj recover --resume` for some saved sessions. The command is `uv tool upgrade --reinstall-package tjentic tjentic`, with `TMPDIR` and `CARGO_TARGET_DIR` as in [D5](#4-decisions). |
| 3. From then on | Every gated command | Nobody: `tj` updates itself |

**Rollback.**

1. Close every `tj` tab. `serve` runs in its own process group, so it outlives them: stop it with `pkill -f 'tj-liste[n]er.*serve'`, and check that `pgrep -f 'tj-liste[n]er'` lists nothing. The bracket keeps the pattern from matching the shell that runs it.
2. Install the earlier build pinned to its commit: `uv tool install --force 'git+https://github.com/tjentic/tjentic.git@<commit>'`.
3. Delete `workflows.sqlite3-journal` if there is one, so SQLite can't apply it to the restored file. Copy the newest `workflows.sqlite3.<time>.<commit>.bak` for that commit over `workflows.sqlite3`.
4. The pinned build starts with its notice and isn't updated. To follow `main` again, install from `@main`.

Given up on rollback: anything written to the database after the copy, such as new sessions, links and waits.

---

## 9. Open questions

- [ ] Can uv replace a running `tj` on Windows, for example by renaming the running files? If a native Windows check shows it can, Windows updates itself too. (owner: whoever builds the Windows native rig for [step 8](core.md#68-step-8-cutover-to-one-tj))
- [ ] Should the end-to-end case run as a native CI job? It costs two builds per run, about 4 minutes. (owner: Tommy)
- [ ] Should CI publish a wheel for each commit on `main`, so an update takes seconds instead of a build? (owner: Tommy, after step 8)

---

## 10. Delivery

| Step | Pull request | State |
| --- | --- | --- |
| This design | [#138](https://github.com/tjentic/tjentic/pull/138), `Refs #61` | Accepted 2 Dec 2026 |
| The check, the copy, the hand-over, the scripts' refusal, the install guide and the tests in [section 7](#7-the-tests) | [#175](https://github.com/tjentic/tjentic/pull/175), `Closes #61` | Built |
| Narrow step 2h's "Offline start" case in the [core design](core.md#step-2h-http-on-tokio-the-marketplace-at-launch-and-plugin-revisions) | [#175](https://github.com/tjentic/tjentic/pull/175) | Done |
| The first install of a build with the check | None: step 2 of [running it](#8-running-it) | Waits for #42 |
| Retry a failed hand-over, and never poll without the lock | [#178](https://github.com/tjentic/tjentic/issues/178) | Superseded by core step 2f: no hand-over is left, and the poller runs only inside the runtime that holds the lock |
| Replace the hand-over with the runtime's upgrade handshake | Core step 2f, [#49](https://github.com/tjentic/tjentic/issues/49) | Built |

---

## 11. Python and Rust checklists

The answers to the [Python design checklist](https://github.com/tjentic/python-standards/blob/583c211b24356017b4750e9fc858f5113a5d4951/plugins/python/skills/conventions/design-checklist/SKILL.md):

| Decision | Answer |
| --- | --- |
| Distribution | The existing `tjentic` distribution |
| Modules | A new package, `tjentic.update`, whose `__init__.py` only re-exports. `installation` holds how this `tj` was installed and from which commit. `git` is the `git ls-remote` adapter, `uv` the `uv tool upgrade` adapter, and `check` the check and the replacing of the process. `tjentic.workflows.store` gains the database copy, `tjentic.listener` gains `request_handover`, `tjentic.folders` gains `cache`, and `tjentic.locking` gains a blocking `wait`. No catch-all module. |
| Public API | `tjentic.update` re-exports `require_current`, `Installation`, `Origin` and `Source`. `installation`: `Installation`, `Origin`, `Source`. `git`: `head`, `SourceError`. `uv`: `upgrade`, `BuildError`. `check`: `require_current`, `UpdateError`. Anything else is underscored. |
| Entry point and I/O | `tjentic.cli.main` reads `os.environ`, the arguments, the clock and the install (through `importlib.metadata` and `sysconfig`), and passes them to `require_current` with `os.execv`. `main` takes `installation` and `replace` as keyword arguments, as it takes `codex_command`. Nothing below reads the process. Importing a module does no I/O. |
| Dependency direction | `cli` → `update.check` → `update.git`, `update.uv`, `update.installation`, `workflows.store`, `listener`, `folders`, `locking` → `errors`. Each error is defined in the module that raises it and rooted at `TjenticError`, so no module imports one above it. |
| Records and values | `Installation`, frozen: origin, commit, source, environment folder and scripts folder. `Installation.read(distribution, scripts)` checks that a Git origin has a 40-character commit and a URL. `Source`, frozen: URL and revision, which is `HEAD` when none was recorded. |
| Closed choices | `Origin`: `TRACKING`, `PINNED`, `EDITABLE`, `FOLDER` and `UNRECORDED`. Each member carries whether it is checked, and its notice if any. |
| Dispatch | None beyond `Origin`'s data. The gated commands are one set in `cli`. |
| Behaviour owner | `Installation` owns `is_current(commit)`. The adapters are module functions over standard-library processes. |
| Open modelling choices | None |
| Adapters | `git.head(source, environment, cwd) -> str` raises `SourceError`. `uv.upgrade(installation, environment, cwd) -> None` raises `BuildError`. Both take the environment as a mapping. |
| Protocols | None. Tests use real `git` against a local repository and a fake `uv` on `PATH`. |
| Exceptions | `InstallationError` in `update.installation`, `SourceError` in `update.git`, `BuildError` in `update.uv` and `UpdateError` in `update.check`, each a `TjenticError`. `OSError`, `subprocess.TimeoutExpired` and `sqlite3.Error` are translated with `raise ... from`. |
| Absence and failure | `Installation.read` returns an `UNRECORDED` installation when there is no `direct_url.json`, because that is a normal install. Every other failure raises. |
| Reporting | `cli.main` already catches `TjenticError`, prints `tj: <message>` and returns 1, and catches `KeyboardInterrupt` and returns 130 |
| Packages compared | **Reading a remote's head:** `dulwich` 1.2.22 (25 Nov 2026), `GitPython` 3.2.1 (14 Oct 2026) and `pygit2` 1.21.0 (4 Nov 2026). None chosen: uv needs the `git` command for a Git install anyway, and GitPython runs that same command. **Reading `direct_url.json`:** `importlib.metadata.Distribution.origin` parses it from Python 3.13, and the `importlib_metadata` 10.2.0 backport (9 Nov 2026) covers 3.12. Not chosen: both return an untyped namespace that still needs a typed reader, and the backport would be the package's first runtime dependency, with two of its own, for one file. The standard library's `json` reads it until the floor reaches 3.13. **The waiting lock:** `filelock` 4.3.2 (27 Nov 2026). Not chosen: it would be a second lock mechanism beside `tjentic.locking`, for one blocking `flock` call that only POSIX needs. **Copying the database:** the standard library's `sqlite3`. |
| Tests | [Section 7](#7-the-tests). The clock is passed in, and no test reaches the network. |
| Toolchain | No change to the Python version, the dependencies or the gate |

The [Rust design checklist](https://github.com/tjentic/rust-standards/blob/263f0415132214dea3b9444e835e6e10d102e045/plugins/rust/skills/conventions/design-checklist/SKILL.md), for the hand-over in `serve`:

| Decision | Answer |
| --- | --- |
| Crates, modules, visibility | The existing `tj` crate. A private `HandOver` type in `cli.rs` beside `serve`: the request file's path, the path `serve` started from and its start time. No new module, nothing exported. |
| Wiring and names | `serve` reads `std::env::current_exe()` and the time once, when it starts, and spawns its successor from that recorded path. It can't use `start()`, whose `current_exe()` ends in " (deleted)" on Linux once the file is replaced. The name says what it is; there's no category word. |
| Values, entities, aggregates, state, events | None |
| Behaviour | `HandOver::new(state)` and `hand_over.take_request()`, which deletes any request and says whether it was newer than the start |
| Ports, wire and row types, storage | None. The store is unchanged. |
| Error enums | Reading the path at start-up fails `serve` through its existing `anyhow` result. A request that can't be read or deleted is logged to `pr-listener.log` and checked again a second later. |
| Panics | None |
| Crates compared | None needed: the standard library reads a file's modification time. `file-id` stays unused here. |
| Tests | The hand-over case in [section 7](#7-the-tests), in `tests/it/dispatch.rs`, with real processes and the existing fake `gh` |
| Toolchain | No change, and no `unsafe` |

---

## 12. Status and change log

Status: built in #175, 2 Dec 2026.

<details>
<summary>Change log</summary>

| Date | Change |
| --- | --- |
| 2 Dec 2026 | Built in #175. Review changed three things: an unreadable install record is a refusal (`InstallationError`); a hand-over request that can't be written after uv installed warns instead of refusing; and `serve` keeps serving, retaking its lock, when the hand-over fails, and waits for deliveries in progress before handing over. The hand-over tests allow 5 seconds and run on Unix only. |
| 2 Dec 2026 | Accepted by Tommy, with D4 decided: refuse while the source can't be reached |
| 1 Dec 2026 | Proposed |
| 1 Dec 2026 | Revised after the review's third pass: the update always writes the hand-over request instead of testing the listener's lock, which could make a starting `serve` exit; rollback patterns can't match their own shell; `take_request` instead of a side-effecting `is_requested`; the scratch-state limit of the hand-over is listed; `GIT_SSH` is respected. |
| 1 Dec 2026 | Revised after the review's second pass: the PR listener hands over only when the update asks, so a development build installed by hand can't restart it against real data; inside a session, a refusal tells the agent to report it instead of naming workarounds; D5 states the remaining PyPI exposure accurately and why build constraints don't fit; SSH batch mode only when no SSH command is set, and the same for uv; rollback says how to stop the listener; a delivery row for narrowing step 2h. |
| 1 Dec 2026 | Revised after an independent review: `--reinstall-package` instead of `--reinstall`, so updates don't re-resolve the build backends; refusals name the pinned install and the clients run on their own; the lock moved to the install, and the copy follows the state folder `cli` uses; D4 marked undecided over its conflict with step 2h; the PR listener now hands over instead of being left to step 2f; `cli.main` takes the install, so tests don't patch internals; errors defined where raised, with no cycle; copies named by time; rollback stops the listener and the journal; options added to D8, D10 to D12; the `verify_native_*` scripts refuse a tracking install. |

</details>

Not verified: uv replacing a running `tj` on Windows, and whether uv's install step is atomic. Everything else was read from `main` at `8ec272b` on 1 Dec 2026, or measured on this machine: the install record, `git ls-remote`'s timing, the build times, and uv picking up each new commit of a throwaway tool.

---

## 13. Glossary

| Term | Meaning |
| --- | --- |
| Gated command | A command that runs the check before anything else ([2.1](#21-commands-that-check-first)) |
| Install record | `direct_url.json` in the installed distribution's metadata, as [PEP 610](https://peps.python.org/pep-0610/) defines it |
| Tracking install | An install from Git that follows a branch or tag |
| Pinned install | An install from Git at one commit |
| Hand-over | The PR listener's `serve` starting the new build in its place when the update asks it to |

Sources, read 1 Dec 2026: [#61](https://github.com/tjentic/tjentic/issues/61), [#42](https://github.com/tjentic/tjentic/issues/42), the [plan](../plans/migration/PLAN.md), the [core design](core.md), [`AGENTS.md`](../AGENTS.md), `src/tjentic/cli.py`, `src/tjentic/folders.py`, `src/tjentic/locking.py`, `src/tjentic/listener.py`, `src/tjentic/workflows/handoff.py`, `src/tjentic/workflows/runner.py`, `tj/src/sqlite.rs`, `tj/src/cli.rs`, `tj/tests/it/dispatch.rs`, `.github/workflows/`, [PEP 610](https://peps.python.org/pep-0610/), `uv tool upgrade --help` (uv 0.13.10), and the install record of the installed `tj`.
