# tj updates itself before a session

| Fact | Value |
| --- | --- |
| Status | Proposed 1 Dec 2026, for Tommy's approval |
| Item | [#61](https://github.com/tjentic/tjentic/issues/61) |
| Behaviour approved | Tommy, 1 Dec 2026: an installed `tj` that is behind updates itself first, and refuses to start, saying why, when it can't ([plan](../../plans/migration/PLAN.md#core-rebuild)) |
| Scope | The Python launcher in `src/tjentic`, which starts every session until [step 8](../architecture/README.md#68-step-8-cutover-to-one-tj) of the core |
| Code read | `main` at `8ec272b`, 1 Dec 2026 |

### In 30 seconds

- Before any command that starts a client, `tj` compares the commit it was built from with the commit its source's branch names now. It reads the first from the install's own record and the second with `git ls-remote`, which took 0.5 to 0.7 seconds here.
- If it is behind, `tj` copies the workflow database, runs `uv tool upgrade --reinstall tjentic` with its build folders under `~/.cache`, checks the new commit, and replaces itself with the new build, which starts the session. A build took 30 seconds when only TJ's code changed and 158 seconds from cold.
- If it can't check or can't update, `tj` starts nothing and says why and what to do. That covers being offline, a failed build, a build that changed nothing, an install uv doesn't manage, and Windows.
- A checkout run in place starts as it is. A build installed from a folder or pinned to a commit starts with a one-line notice, because neither follows a branch.
- Tests never reach real data. A local bare repository stands in for GitHub and a fake `uv` for the installer, and every folder comes from the test's scratch environment.

---

## 1. The problem

| Problem | Effect | Fixed by |
| --- | --- | --- |
| An installed `tj` stays at the commit it was built from until someone reinstalls it | On 30 Nov 2026 a `tj` built before [`0f3f7cf`](https://github.com/tjentic/tjentic/commit/0f3f7cf) installed `rust@tjentic-project` beside `rust@tjentic`, and agents checked step 2a against stale rules ([plan](../../plans/migration/PLAN.md#step-2a-lanes-and-clients)). On 1 Dec 2026 the installed `tj` here was at `f2cfe3e` while `main` was at `8ec272b`. | Checking before every session and updating first ([the plan](#3-the-plan)) |
| Nothing tells you the build is old | Every session looks the same whichever build starts it | Starting nothing on a build that can't be checked or updated ([what tj prints](#5-what-tj-prints)) |

The obvious shortcuts fail:

- **A note asking people or agents to reinstall** is the kind of fix the [principles](../../AGENTS.md#principles) rule out: a mistake TJ could prevent is TJ's to prevent.
- **Comparing version numbers** can't work: the package's version is always `0.0.0`, and nothing is released.
- **Updating in the background for next time** leaves the session in front of you on the stale build, which is the failure itself.

---

## 2. The boundary

| Inside | Outside | Talks to |
| --- | --- | --- |
| The check and the update in the Python launcher, for the commands in [2.1](#21-commands-that-check-first) | The Rust session commands, `tj-listener codex` from step 3 and `tj-listener claude` from step 6: each gets the same check, in Rust, in the step that adds it | `git ls-remote`, for the source's current commit |
| A checked copy of the workflow database before each update | Retiring a running PR listener or runtime on the old build: [step 2f](../architecture/README.md#step-2f-tokio-and-the-runtime)'s upgrade case owns it | `uv tool upgrade`, which builds and installs |
| The install guide, which moves to a Git install | Keeping plugins current, which is [step 4a](../architecture/README.md#step-4a-live-updates) | The install's [PEP 610](https://peps.python.org/pep-0610/) record, `direct_url.json` |
| Tests | Updating Claude Code or Codex, which `clients.toml` pins | The workflow database file |
| | Prebuilt wheels, which would make an update take seconds ([open questions](#9-open-questions)) | |

### 2.1 Commands that check first

| Command | Checks first | Why |
| --- | --- | --- |
| `tj claude`, `tj codex` | Yes | Each starts a client |
| `tj recover --resume` | Yes | It resumes a client |
| `tj handoff` with a task, `--retry` or `--to` | Yes | It works out and opens the recipient's launch, so an old build would launch it with old settings |
| `tj workflow`, apart from `status` | Yes | Each operation but `status` can start Codex for a check or an assignment |
| `tj plugins update` | Yes | It writes the clients' plugin installs, which is what the stale build got wrong on 30 Nov |
| `tj handoff --accept` or `--cancel`, `tj workflow status`, `tj recover` searches, `tj sessions`, `tj item`, `tj watch`, `tj plugins check`, `--help`, `--version` | No | None starts a client or writes plugin settings. `tj watch` runs inside a session, where a build would stall it. |

The PR listener's wake-up check, `python -m tjentic.watch.preflight`, isn't gated either: it reads a thread that is already open and starts no session.

---

## 3. The plan

Each step runs before the command does anything else, so nothing is half-started when the check refuses.

| Step | What `tj` does | Why |
| --- | --- | --- |
| 1. Read this build | Reads `direct_url.json` from the `tjentic` distribution's metadata with `importlib.metadata`, and sorts the install into one of the kinds in [decision D3](#4-decisions). Only an install that follows a branch or tag goes on to step 2; the others start as D3 says. | uv and pip write this file for every install from Git, a folder or an archive: here it holds `https://github.com/tjentic/tjentic.git`, `requested_revision` `main` and `commit_id` `f2cfe3e…` |
| 2. Wait for the update lock | Takes `update.lock` in the state folder, beside the database. If another `tj` holds it, prints that it is waiting and blocks. | Two tabs opened together must not build twice or install over each other |
| 3. Read the source | Runs `git ls-remote` for `refs/heads/<rev>` and `refs/tags/<rev>` (`HEAD` when no revision was given) at the recorded URL, with `GIT_TERMINAL_PROMPT=0` and a 30-second limit | The same URL and Git transport uv installs from, any Git host, no login ([decision D2](#4-decisions)) |
| 4. Read this build again | Reads `direct_url.json` again from disk | Another `tj` may have updated while this one waited. If the commit on disk differs from the one this process runs, this process skips to step 9 with no build. If it is the one this process runs and the source names it too, `tj` releases the lock and the command goes on. |
| 5. Check it can update | Refuses on Windows, without a `uv-receipt.toml` in the install's environment, or without `uv` on `PATH` | Each is a case where the update would fail part-way or touch the wrong install ([decisions D5 and D10](#4-decisions)) |
| 6. Copy the database | Copies `workflows.sqlite3` to `workflows.sqlite3.<12-character commit>.bak` and keeps the three newest such copies | Once uv installs, any `tj` can run the new build, which may migrate or change the data ([decision D7](#4-decisions)) |
| 7. Update | Runs `uv tool upgrade --reinstall tjentic` with the output shown in the terminal ([decision D5](#4-decisions)) | uv builds before it touches the install, so a failed build leaves the old one working |
| 8. Check the result | Reads `direct_url.json` again. If the commit hasn't changed, refuses. | uv can exit 0 and install nothing new, for example from a stale cache |
| 9. Start the new build | Releases the lock and replaces the process with the new build's `tj`, with the same arguments | The running process holds the old code in memory, and new modules would load from the new build, so the command must run again in a fresh process ([decision D9](#4-decisions)) |

The new build runs the check again. If `main` moved during the build, it updates once more. Each extra round needs another merge during a build, so in practice there is at most one.

---

## 4. Decisions

| Decision | Status | Chosen |
| --- | --- | --- |
| D1. What "behind" means | Decided | The commit in the install's record differs from the commit its recorded branch or tag names now |
| D2. Where the latest commit is read | Decided | `git ls-remote` at the recorded URL |
| D3. Installs that don't follow a branch | Decided | A checkout run in place starts silently. A folder, archive or pinned install starts with a notice. |
| D4. When the source can't be reached | Decided, as Tommy approved; [an open question](#9-open-questions) asks whether to soften it | Refuse |
| D5. How the update runs | Decided | `uv tool upgrade --reinstall tjentic`, `TMPDIR` and `CARGO_TARGET_DIR` under the cache folder |
| D6. How long a build may take | Decided | No cut-off. `tj` says how long it usually takes, and Ctrl-C stops it. |
| D7. The database copy | Decided | A checked copy named for the running build's commit, before uv runs, three kept |
| D8. Two `tj` at once | Decided | One update lock, then a second look at the installed commit |
| D9. Starting the new build | Decided | `os.execv` of the new `tj` with the same arguments |
| D10. Windows | Decided until checked natively | Refuse, with the command to run |
| D11. Where the code lives | Decided | The Python launcher, until step 8 moves it into Rust |
| D12. The running PR listener | Decided | Left to step 2f |

<details>
<summary>D1. What "behind" means</summary>

| Option | Chosen | Rejected because |
| --- | --- | --- |
| **The recorded commit differs from the branch's current commit** | Yes | |
| Version numbers | | Always `0.0.0`; nothing is released |
| The build's age | | A day-old build can be current and an hour-old one behind |
| Ancestry, from GitHub's compare API | | It needs a login or a rate-limited API, and adds nothing on `main`, which a ruleset protects from force-pushes, so a different commit is a newer one |

Given up: an install from a branch that was force-pushed backwards is "behind" too, and is updated to whatever the branch names. That is what reinstalling it would do.

</details>

<details>
<summary>D2. Where the latest commit is read</summary>

| Option | Chosen | Rejected because |
| --- | --- | --- |
| **`git ls-remote` at the URL in the install's record** | Yes. 0.54, 0.71 and 0.66 seconds in three runs here. | |
| GitHub's REST API without a login | | 60 requests an hour per address, and GitHub only |
| `gh api` | | Needs a login, and GitHub only |
| A cached answer, reused for some minutes | | Saves half a second but adds a state file and a window in which a stale build starts |

The URL comes from the install's record, written when it was installed, never from the repository the command runs in. A repository can't point the update somewhere else.

The query names `refs/heads/<rev>` and `refs/tags/<rev>`, and `tj` keeps only the lines whose name matches exactly, because `git ls-remote` matches the end of a name and `main` also matches `refs/heads/feature/main`. An annotated tag is read through its `^{}` line, the commit it points to. A branch wins over a tag of the same name. A source with neither is refused ([what tj prints](#5-what-tj-prints)).

</details>

<details>
<summary>D3. Installs that don't follow a branch</summary>

| Install, as its record shows it | `tj` does | Why |
| --- | --- | --- |
| Git, with a branch or tag, or none | Checks and updates | The normal install, which the install guide will give |
| Git, pinned to a commit (`requested_revision` is a prefix of `commit_id`) | Starts, with a notice | You chose that build, for example to roll back ([running it](#8-running-it)) |
| A folder, installed in place (`dir_info.editable`) | Starts, silently | `uv run tj` in a checkout runs that checkout's code, which is what a contributor wants |
| A folder copied at install, or a wheel or archive | Starts, with a notice | It has no branch to follow. CI's native jobs and the `verify_native_*` scripts install a wheel this way. |
| No record | Starts, with a notice | An install from a package index, which TJentic doesn't publish to |

Refusing a folder install was rejected: [contributors test an installed build](../../AGENTS.md#verify-a-contribution) by installing from their checkout with scratch profiles. The notice still says, every time, that the build isn't kept current.

</details>

<details>
<summary>D4. When the source can't be reached</summary>

| Option | Chosen | Rejected because |
| --- | --- | --- |
| **Refuse, saying why** | Yes, as approved and as #61's acceptance asks | |
| Start with a warning | | A stale build starts, which is the failure this change exists to stop |
| Start if a check in the last few hours found this build current | | Not approved; it bounds the staleness rather than ending it. Kept as an [open question](#9-open-questions). |

Why refusing costs little: both clients need the network for every turn, so an offline session can't do anything anyway. Given up: while GitHub is down and the model's API is up, no session starts until GitHub answers.

</details>

<details>
<summary>D5. How the update runs</summary>

`tj` runs `uv tool upgrade --reinstall tjentic` with this environment added to its own:

| Variable | Value | Why |
| --- | --- | --- |
| `UV_TOOL_DIR` | The folder above the running install's environment | uv upgrades exactly the install that is running, whatever the shell's settings say |
| `TMPDIR` | `<cache>/tjentic/build/tmp` | On this machine `/tmp` is a small tmpfs with a per-user quota. A Rust build there fills it and breaks every shell. |
| `CARGO_TARGET_DIR` | `<cache>/tjentic/build/target` | Dependencies compile once and later builds reuse them: 158 seconds from cold, 30 seconds with only TJ's crate changed, measured with `uv build` on 12 cores. The folder held 455 MB after one build. |

`<cache>` is `$XDG_CACHE_HOME`, or `~/.cache` when it is unset. A new `folders.cache` reads it from the environment passed in, as `folders.state` does.

`--reinstall` implies `--refresh`, so uv fetches the branch again instead of reusing its cached answer. `tjentic` has no dependencies, so it is the only package rebuilt. uv's and cargo's output go to the terminal, so you see the build progress.

| Option | Chosen | Rejected because |
| --- | --- | --- |
| **uv rebuilds from the source** | Yes | |
| Prebuilt wheels from CI | Deferred | It needs a publishing workflow and a place to host each build. Kept as an [open question](#9-open-questions). |
| Refuse with the command to run | | You would type the command each time, which the update exists to avoid |
| Leave `TMPDIR` and `CARGO_TARGET_DIR` alone | | The build lands in `/tmp`, and every build starts cold |

Given up: the cache folder grows when dependencies change. It holds only disposable data, as the XDG cache folder should, so clearing it costs one cold build.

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

Before uv runs, `tj` copies `workflows.sqlite3` with SQLite's `VACUUM INTO`, the way the Rust store's `DatabaseFile::preserve` copies it before a schema upgrade. It writes the copy as `.partial`, syncs it, opens it to check that `user_version` matches the source, and renames it to `workflows.sqlite3.<commit>.bak`. `<commit>` is the first 12 characters of the running build's commit. It then deletes all but the three newest copies named that way. It never deletes the store's own `workflows.sqlite3.vN.bak` copies. With no database yet, there is nothing to copy.

| Option | Chosen | Rejected because |
| --- | --- | --- |
| **A copy before every update, named for the build that wrote the data** | Yes | |
| Only the store's copy before a schema upgrade | | A new build can change rows without a new schema version, and that copy doesn't say which build wrote it |
| A copy after uv installs, before the new build starts | | By then another tab or a session's helper can already have run the new build |
| Keep every copy | | One per merge to `main`, several a day. Three cover a bad build found a couple of merges later; the database is 0.5 MB today. |

A copy that fails stops the update and starts nothing, so an update never runs without a restore point. The copy lives in Python's `tjentic.workflows.store`, beside the code that already opens the database from Python.

</details>

<details>
<summary>D9. Starting the new build</summary>

`tj` replaces itself with `os.execv` on the new build's `tj` script in the same environment, the folder `sysconfig.get_path("scripts")` names, as `listener_path` finds `tj-listener`. The arguments are the same as the original command. The process ID, the terminal and the process group stay the same, so the session starts in the same tab like any other.

| Option | Chosen | Rejected because |
| --- | --- | --- |
| **Replace the process** | Yes | |
| Go on in the same process | | It holds the old modules in memory, and any module it imports later would come from the new build |
| Run the new build as a child and pass on its exit code | | Two processes for one session, and a second Python waiting in each tab |

</details>

<details>
<summary>D10 to D12. Windows, where the code lives, the running PR listener</summary>

| Decision | Chosen | Why | Given up |
| --- | --- | --- | --- |
| D10. Windows | Refuse with the command to run from a plain shell once every `tj` is closed | Windows can't replace a running program. `tj.exe`, and often `tj-listener.exe serve`, run during the update, so uv would fail part-way and could leave the install half-replaced. | Windows doesn't update itself until a native Windows check shows it can ([open questions](#9-open-questions)) |
| D11. Where the code lives | The Python launcher | Python starts every session until step 8, the process that must replace itself is Python's, and the standard library reads the install record and copies the database | Step 8 rewrites it in Rust with the rest of the launcher, and steps 3 and 6 add the check to the Rust session commands. The build's pull request adds both to the plan. |
| D12. The running PR listener | Untouched | Step 2f replaces the listener's `serve` with the runtime, whose upgrade case retires the old build by file identity. Changing `serve` now is work step 2f throws away. | Until step 2f, a PR listener that was running keeps the old build's code until its waits end ([risks](#6-what-could-go-wrong)) |

</details>

---

## 5. What `tj` prints

Everything goes to standard error. The command shown is the one you ran. A refusal exits with status 1, as every `tj` error does, and starts nothing.

| When | `tj` prints |
| --- | --- |
| Behind, updating | `tj: this build (f2cfe3e) is behind main at https://github.com/tjentic/tjentic.git (8ec272b). Updating before tj claude starts; this usually takes about 30 seconds, up to 3 minutes for a first build.` |
| Updated | `tj: updated to 8ec272b. Starting tj claude.` |
| Waiting for another `tj` | `tj: another tj is updating this install. Waiting for it to finish.` |
| The source can't be reached | `tj: can't tell whether this build (f2cfe3e) is current: git ls-remote https://github.com/tjentic/tjentic.git failed: <git's message>. Nothing started, because an old build must not run. Check the network, then run tj claude again.` |
| The branch is gone | `tj: https://github.com/tjentic/tjentic.git has no branch or tag named main, which this build follows. Nothing started. Install tj again from a branch that exists.` |
| `git` or `uv` missing | `tj: can't update this build (f2cfe3e) to 8ec272b: uv isn't on PATH. Nothing started.` |
| The build failed | `tj: the update from f2cfe3e to 8ec272b failed: uv exited with status 2; its output is above. f2cfe3e is still installed, and nothing started. Run tj claude again once the cause is fixed.` |
| Stopped with Ctrl-C | `tj: the update from f2cfe3e to 8ec272b was stopped. Nothing started; tj claude tries again.` |
| uv changed nothing | `tj: uv finished, but tj is still at f2cfe3e instead of 8ec272b. Nothing started.` |
| The copy failed | `tj: can't copy the workflow database before updating: <reason>. Nothing started, and the database is as this build left it.` |
| Not a uv tool | `tj: this build (f2cfe3e) is behind 8ec272b, but uv tool didn't install it, so tj can't update it. Nothing started. Install it with: uv tool install git+https://github.com/tjentic/tjentic.git@main` |
| Windows | `tj: this build (f2cfe3e) is behind 8ec272b, and Windows can't replace tj while it runs. Nothing started. Close every tj, then run: uv tool upgrade --reinstall tjentic` |
| Folder, archive or no record | `tj: this build was installed from <path or URL>, so it isn't kept up to date. Install from https://github.com/tjentic/tjentic.git to keep it current.` Then the command starts. |
| Pinned | `tj: this build is pinned to f2cfe3e, so it isn't updated. Install from main to follow it again.` Then the command starts. |

---

## 6. What could go wrong

| Risk | What is done about it |
| --- | --- |
| Load on GitHub | One `git ls-remote` per gated command, a few dozen a day. Cold builds also download crates from crates.io. |
| Nobody else hears of a refusal | The person who ran the command sees it. Nothing else depends on a session starting. |
| Callers that install `tj` differently | CI's native jobs and `scripts/verify_native_*` install a wheel, so they get the notice and no update. The build's pull request checks that their output still passes. |
| An agent's `tj handoff` builds inside its command | The agent's tool shows the build and may hit its own time limit. A killed update starts nothing and the next command retries it. |
| Sessions already open see the new build | Their own Python process keeps the old code, but helpers they start afterwards, such as `tj-listener register`, run the new build. A changed argument fails with an error and no data written; restarting the session fixes it. The runtime's protocol number in [step 2f](../architecture/README.md#step-2f-tokio-and-the-runtime) ends this. |
| A running PR listener on the old build reads a newer schema | It keeps running until its waits end. The store's migrations so far only add tables. Step 2f retires it, and the build's pull request records the gap in the plan until then. |
| An install interrupted part-way | uv builds first and installs in under a second, so only an interrupt in that second can leave a half-written install. Then `tj` may not start at all, and `uv tool install --force git+https://github.com/tjentic/tjentic.git@main` repairs it. Not verified: whether uv's install is atomic. |
| A new build damages the data | The copy from [decision D7](#4-decisions) is taken before uv runs. The store's own `.vN.bak` copy is still taken before a schema upgrade. Pruning keeps three and never touches a `.vN.bak`. |
| A lock left behind | The operating system releases the lock when its process ends, even on a crash. |
| Updating again and again | Each round needs a new merge during the build. The check after uv ([section 3](#3-the-plan), step 8) refuses an update that installs nothing new, so a stale uv cache can't loop. |
| The wrong install updated | `UV_TOOL_DIR` names the running install's folder. A dev checkout run in place is never updated. |
| A private source asks for a password | `GIT_TERMINAL_PROMPT=0` makes `git` fail instead, which is a refusal. |
| Tests reach real data | [The tests](#7-the-tests) set every folder in the scratch environment and use only `file://` sources. |

---

## 7. The tests

The tests live in `tests/test_update.py`, apart from the CLI cases in `tests/test_cli.py`. Each runs against a fake install: an environment folder holding a `direct_url.json`, a `uv-receipt.toml` and a fake `uv` script. The script records its arguments and environment and rewrites the record to the source's new commit, or fails, as each case needs. A local bare repository, reached through a `file://` URL, stands in for GitHub. The test passes in the function that replaces the process, so it can record the call. The autouse `private_state` fixture also sets `XDG_CACHE_HOME`, `UV_TOOL_DIR` and `UV_TOOL_BIN_DIR` to scratch folders, so no test reaches the real cache or install.

| Case | Passes when | Test |
| --- | --- | --- |
| Behind, updates, then starts | With the install at A and the source's `main` at B, `tj claude` runs `uv tool upgrade --reinstall tjentic` once. `TMPDIR` and `CARGO_TARGET_DIR` are under the scratch cache and `UV_TOOL_DIR` names the install. The process is replaced by the install's `tj claude` with the same arguments, and no client was started by the old build. | `test_behind_install_updates_before_the_session` |
| Current, starts at once | With the install at B, uv never runs and the command goes on | `test_current_install_starts_without_updating` |
| Offline | With the source missing, the command refuses with the "can't tell" message and status 1, and neither uv nor the client runs | `test_unreachable_source_refuses` |
| Build fails | With uv failing, the command refuses naming both commits and uv's status, nothing starts, and the install is still at A | `test_failed_build_refuses` |
| uv changed nothing | With uv exiting 0 and leaving A, the command refuses | `test_unchanged_install_refuses` |
| Copy before the update | When uv runs, `workflows.sqlite3.<A>.bak` already exists with the database's rows and `user_version`. After a fourth update only three copies remain, and a `.v3.bak` is untouched. | `test_database_is_copied_before_the_update` |
| Copy fails | With the state folder read-only, the command refuses and uv never runs | `test_failed_copy_refuses` |
| Two at once | Two launches against one behind install, in two processes, run uv once. The second replaces itself without a build. | `test_concurrent_launches_build_once` |
| Exact branch | A source holding `refs/heads/feature/main` at C and `refs/heads/main` at B compares against B | `test_branch_is_matched_exactly` |
| Installs that don't follow a branch | Run in place: no `git` and no notice. A folder, a wheel or a pinned commit: the notice, then the command starts. | `test_untracked_installs_start` |
| Not a uv tool | A Git install with no receipt, behind its source, refuses with the install command | `test_install_without_receipt_refuses` |
| Windows | On Windows CI, a behind install refuses with the command, and uv never runs | `test_windows_refuses_with_the_command` |
| Which commands check | Every command in [2.1](#21-commands-that-check-first) marked "yes" runs the check before its own work. Every one marked "no" never reads the source. | `test_cli.py::test_session_commands_check_for_updates` |
| Installed, end to end | On Linux, with scratch `HOME`, `XDG_*`, `UV_TOOL_DIR` and `UV_TOOL_BIN_DIR`, a real `uv tool install` from a local clone at A, then a commit B on its `main`. The installed `tj claude`, with a stand-in `claude` on `PATH`, builds and installs B, copies the database, and starts the stand-in from build B. | `scripts/verify_self_update.py`, run by hand and recorded in the pull request |

Without the change, the first nine cases fail on `main` today: the command starts on the old build and nothing calls uv.

---

## 8. Running it

**Prerequisites.** `git`, `uv`, `cargo` and a C compiler on `PATH`, which a Git install already needs. `tj` is installed with `uv tool install git+https://github.com/tjentic/tjentic.git@main`. The install guide changes from `uv tool install .` to this command in the build's pull request, and says that a folder install isn't kept current.

| Step | Where | Who |
| --- | --- | --- |
| 1. Merge the build's pull request | GitHub | The agent, once the checks pass |
| 2. Install a build that has the check, once, by hand | Tommy's machine, after [#42](https://github.com/tjentic/tjentic/issues/42) merges | Tommy says when. The installed build has no check, so it can't update itself into one. The command is `uv tool upgrade --reinstall tjentic` with `TMPDIR` and `CARGO_TARGET_DIR` as in [decision D5](#4-decisions). |
| 3. From then on | Every gated command | Nobody: `tj` updates itself |

**Rollback.** Close every `tj`. Install the earlier build pinned to its commit with `uv tool install --force 'git+https://github.com/tjentic/tjentic.git@<commit>'`. Restore `workflows.sqlite3.<commit>.bak` over `workflows.sqlite3`. The pinned build starts with its notice and isn't updated. To follow `main` again, install from `@main`.

---

## 9. Open questions

- [ ] Should a GitHub outage stop every session, or may a build that a check found current in the last few hours start? Recommendation: stop them, as approved. (owner: Tommy)
- [ ] Can uv replace a running `tj` on Windows, for example by renaming the running files? If a native Windows check shows it can, Windows updates itself too. (owner: whoever builds the Windows native rig for [step 8](../architecture/README.md#68-step-8-cutover-to-one-tj))
- [ ] Should CI publish a wheel for each commit on `main`, so an update takes seconds instead of a build? (owner: Tommy, after step 8)

---

## 10. Delivery

| Step | Pull request | State |
| --- | --- | --- |
| This design | This page's pull request, `Refs #61` | Proposed; waits for Tommy |
| The check, the copy, the install guide and the tests in [section 7](#7-the-tests) | One pull request, `Closes #61` | Not started; waits for this design to be accepted |
| The first install of a build with the check | None: step 2 of [running it](#8-running-it) | Waits for #42 |

---

## 11. Python and Rust checklists

The answers to the [Python design checklist](https://github.com/tjentic/python-standards/blob/583c211b24356017b4750e9fc858f5113a5d4951/plugins/python/skills/conventions/design-checklist/SKILL.md):

| Decision | Answer |
| --- | --- |
| Distribution | The existing `tjentic` distribution |
| Modules | A new package, `tjentic.update`. `tjentic.update.installation` holds `Installation`, how this `tj` was installed and from which commit, read from `direct_url.json`. `tjentic.update.git` is the `git ls-remote` adapter, and `tjentic.update.uv` the `uv tool upgrade` adapter. `tjentic.update` itself holds the check and the replacing of the process. `tjentic.workflows.store` gains the database copy, `tjentic.folders` gains `cache`, and `tjentic.locking.exclusive` gains a waiting mode. No catch-all module. |
| Public API | `tjentic.update`: `require_current` and `UpdateError`. `tjentic.update.installation`: `Installation` and `Origin`. The adapters' functions are public in their modules; anything else is underscored. |
| Entry point and I/O | `tjentic.cli.main` calls `require_current` with `os.environ`, the state folder, the arguments and `os.execv`. Nothing else reads the process environment. Importing a module does no I/O. |
| Dependency direction | `cli` → `update` → `update.installation`, `update.git`, `update.uv`, `workflows.store`, `folders`, `locking`. The adapters import only `installation` and `errors`, so no cycle can arise. |
| Records and values | `Installation`, a frozen dataclass: origin, commit, source URL and revision, and the environment folder. `Installation.read` checks that a Git origin has a 40-character commit and a URL. `Source`, frozen: URL and revision, where the revision is `HEAD` when none was recorded. |
| Closed choices | `Origin`: `TRACKING`, `PINNED`, `EDITABLE`, `FOLDER` and `UNRECORDED`. Each member carries whether it is checked and its notice, if any. |
| Dispatch | None beyond `Origin`'s data. The gated commands are one set in `cli`. |
| Behaviour owner | `Installation` owns `is_behind(commit)` and `source`. The adapters are module functions over standard-library processes. |
| Open modelling choices | None |
| Adapters | `update.git.head(source, environment) -> str` raises `SourceError`. `update.uv.upgrade(installation, environment) -> None` raises `BuildError`. Both take the environment as a mapping. |
| Protocols | None. Tests use real `git` against a local repository and a fake `uv` on `PATH`. |
| Exceptions | `UpdateError(TjenticError)` in `tjentic.update`, with `SourceError` and `BuildError` under it in their adapters. `OSError` and `subprocess.TimeoutExpired` are translated with `raise ... from`. `sqlite3.Error` from the copy becomes `UpdateError`. |
| Absence and failure | `Installation.read` returns an `UNRECORDED` installation when there is no `direct_url.json`, because that is a normal install. Every other failure raises. |
| Reporting | `cli.main` already catches `TjenticError`, prints `tj: <message>` and returns 1. It also catches `KeyboardInterrupt` and returns 130. |
| Packages compared | Reading a remote's head: `dulwich` 1.2.22 (25 Nov 2026), `GitPython` 3.2.1 (14 Oct 2026) and `pygit2` 1.21.0 (4 Nov 2026). None chosen: uv needs the `git` command for a Git install anyway, and GitPython runs that command itself. Reading `direct_url.json`: no package found outside pip's internals, so the standard library's `json`. Copying the database: the standard library's `sqlite3`. |
| Tests | [Section 7](#7-the-tests). No test reads the clock or the network. |
| Toolchain | No change to the Python version, the dependencies or the gate |

The Rust checklist doesn't apply: the change touches no Rust code. `tj-listener` is built the same way, only into the `CARGO_TARGET_DIR` above.

---

## 12. Status and change log

Status: proposed, 1 Dec 2026.

<details>
<summary>Change log</summary>

| Date | Change |
| --- | --- |
| 1 Dec 2026 | Proposed |

</details>

Not verified: uv replacing a running `tj` on Windows, and whether uv's install step is atomic. Everything else was read from `main` at `8ec272b` on 1 Dec 2026, or measured on this machine: the install record, `git ls-remote`'s timing and the build times.

---

## 13. Glossary

| Term | Meaning |
| --- | --- |
| Gated command | A command that runs the check before anything else ([2.1](#21-commands-that-check-first)) |
| Install record | `direct_url.json` in the installed distribution's metadata, as [PEP 610](https://peps.python.org/pep-0610/) defines it |
| Tracking install | An install from Git that follows a branch or tag |
| Pinned install | An install from Git at one commit |

Sources, read 1 Dec 2026: [#61](https://github.com/tjentic/tjentic/issues/61), the [plan](../../plans/migration/PLAN.md), the [core design](../architecture/README.md), [`AGENTS.md`](../../AGENTS.md), `src/tjentic/cli.py`, `src/tjentic/folders.py`, `src/tjentic/locking.py`, `src/tjentic/listener.py`, `src/tjentic/workflows/handoff.py`, `tj/src/sqlite.rs`, `tj/src/cli.rs`, [PEP 610](https://peps.python.org/pep-0610/), `uv tool upgrade --help` (uv 0.13.10), and the install record of the installed `tj`.
