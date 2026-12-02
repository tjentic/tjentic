# TJentic migration plan

## Current checkpoint

**1 December 2026.** The current work is the [core rebuild](#core-rebuild): TJentic's core is rebuilt in Rust around a driver per client before any feature is added. Tommy approved the [core design](../../designs/core.md) in [PR #30](https://github.com/tjentic/tjentic/pull/30) on 30 November 2026, after settling its seven [decisions before building](../../designs/core.md#decisions-before-building). [Step 1](../../designs/core.md#61-step-1-package-rulesets-merge-policy-and-ci) merged in [PR #37](https://github.com/tjentic/tjentic/pull/37) with its checks passing: `listener/` is now `tj/`, `clients.toml` pins the clients CI installs, `.tjentic/config.toml` holds `merge = "agents"`, `plugin-tools` and `renovate-config` have the `main` ruleset, and a "Rulesets hold" check runs on every pull request and daily. [Step 2a](#step-2a-lanes-and-clients), lanes and clients, merged in [PR #38](https://github.com/tjentic/tjentic/pull/38), and [PR #39](https://github.com/tjentic/tjentic/pull/39) brought it to the Rust standards, merged once reviewed and green as Tommy asked on 1 December 2026. [Step 2b](#step-2b-plugin-selections-and-the-marketplace), plugin selections and the marketplace, is delivered by [PR #136](https://github.com/tjentic/tjentic/pull/136), and [step 2c](#step-2c-conventions), conventions from a revision's tree, by [PR #143](https://github.com/tjentic/tjentic/pull/143). Parts 2i to 2l and step 3b, which close finished sessions, remove their worktrees and make `tj recover` reopen the unfinished ones, are proposed in the [session lifecycle design](../../designs/session-lifecycle.md) ([#150](https://github.com/tjentic/tjentic/issues/150)) and await Tommy's acceptance. TJentic tracks its work in this repository's GitHub Issues ([tracker selection](../../.tjentic/tracker.toml)). Items for the remaining TJ Agents capabilities are filed only after the maintainer has reviewed the move-over list, one line per capability. Recovery merged in [PR #12](https://github.com/tjentic/tjentic/pull/12). Agent messaging, status subscriptions and dependency waits remain later workflow work. [Legacy sources and authoring evidence](SOURCES.md) · [Managed workflow roadmap](#managed-workflow-roadmap)

| Capability | Verified state | Where to resume |
| --- | --- | --- |
| Session store and recovery | [PR #12](https://github.com/tjentic/tjentic/pull/12) moves the session store into the Rust listener. Installed Linux tests recovered the original Claude and Codex UUIDs in their recorded directories after shutdown, delivered selected standards and TJ tools, and refused competing writers. Managed Codex terminals released the writer on exit. [PR #20](https://github.com/tjentic/tjentic/pull/20) moves the listener's stores from rusqlite to Diesel and keeps Python's `user_version` chain. [PR #12](https://github.com/tjentic/tjentic/pull/12) · [Decision record and evidence](STORE.md) · [Diesel decisions](STORE.md#diesel) | A live upgrade/import is a separate operator decision. Windows native recovery remains unverified. [Session import guide](../../docs/sessions/README.md#move-tj-agents-sessions-into-tj) |
| Work-item creation | [PR #13](https://github.com/tjentic/tjentic/pull/13) adds `tj item create` and the injected `create_item` tool for the project's chosen GitHub Issues or Azure Boards tracker. Both native hosts exercised both tracker fixtures. Eight calls produced four writes. Follow-up [PR #14](https://github.com/tjentic/tjentic/pull/14) confirms the parent and credential before recording a request, records a signed-out `gh` as unsent, and keeps one request identity for Windows line endings. [PR #16](https://github.com/tjentic/tjentic/pull/16) replaces the organization-URL variable: the user approves each Azure DevOps Server collection once with `tj item allow`. Live tracker writes remain unverified. [PR #13](https://github.com/tjentic/tjentic/pull/13) · [PR #14](https://github.com/tjentic/tjentic/pull/14) · [PR #16](https://github.com/tjentic/tjentic/pull/16) · [Design and verification](ITEMS.md) | TJentic tracks its own work in this repository's GitHub Issues ([tracker selection](../../.tjentic/tracker.toml)). Record every work item with `tj item create`, from the CLI or either managed host. [Tracker setup and retry guide](../../docs/items/README.md) |
| Project-selected standards and plugin repair | [PR #6](https://github.com/tjentic/tjentic/pull/6) merged at [`cd3f744`](https://github.com/tjentic/tjentic/commit/cd3f744edacfd6f6086cfa218ab84eb305e16770). Claude and Codex received each selected publisher’s text once on fresh launch across two unrelated repos, and zero in the unselected control. An intact install receipt could hide missing files. Explicit update now repairs that case. [Native check](https://github.com/tjentic/tjentic/actions/runs/46159877792) | Keep the two-repo switch and damaged-install cases when changing refresh. Automatic adoption in an already-open session is still a separate capability. |
| Managed sessions and linked PRs | [PR #5](https://github.com/tjentic/tjentic/pull/5) was exercised at [`71216a3`](https://github.com/tjentic/tjentic/tree/71216a3997d5e5f84b92b2745572e80e89406c11). On both hosts, ten simulated minutes of pending CI caused zero model requests. After an offline merge, duplicate observations produced one local closeout. The installed-wheel runs used real native clients, a local model endpoint and a simulated forge. [Native and platform checks](https://github.com/tjentic/tjentic/pull/5/checks) | Targeted review reproduced and fixed an unrelated nested bare repository appearing in recovery results and an accepted Claude handoff retry requiring Codex. Continue the inherited Python review with the workflow runner, checks and persistence. The preview opens handoff tabs in Kitty. Compare tmux and Windows Terminal with the legacy adapters before deciding their scope. Tracker and terminal cleanup follow recovery of the decision. |
| Session recovery | Superseded by the session store row above: `tj recover` searches Claude and Codex, and every resume runs through the managed launcher in the recorded directory. | Continue from the session store row. |
| Contributor plugin selection across repositories | New-repo setup and the project generators use a replaceable catalog that maps project inputs to publishers. An unrelated file type and publisher can be selected without changing the engine. [Template](https://github.com/tjentic/plugin-template/pull/4) · [Python](https://github.com/tjentic/python-standards/pull/6) · [Rust](https://github.com/tjentic/rust-standards/pull/8) | Keep each consumer’s selection explicit. Exercise both a selected checkout and an unrelated control when changing a generator or publisher. The catalog moves into `tjentic/marketplace`, which pins every plugin once; see the [core rebuild](#core-rebuild). |

The [handoff assessment](https://github.com/tjentic/tjentic/pull/8) and [terminal guides](https://github.com/tjentic/tjentic/pull/9) document how the managed preview chose a lane by assessment, which the stated lane has since replaced, and how to use the installed session, handoff and recovery commands.

### Step 2a: lanes and clients

[Design and acceptance cases](../../designs/core.md#step-2a-lanes-and-clients).

Merged in [PR #38](https://github.com/tjentic/tjentic/pull/38), all six CI checks passing. [PR #39](https://github.com/tjentic/tjentic/pull/39) brought it to the Rust standards and merged once reviewed and green (Tommy, 1 December 2026). Last local gate, Rust 1.100: 126 library, 4 binary and 111 integration tests.

Tommy hasn't read [PR #39](https://github.com/tjentic/tjentic/pull/39)'s changes himself. He asked for it to be reviewed with `dev:review` and merged; agents reviewed it, in a fresh review, a second pass and two `dev:review` runs.

| What failed | Fix |
| --- | --- |
| Before the merge: a designed name Clippy refused, an empty client table accepted, equal ladders comparing unequal, panics on a closed pipe, a model with control characters, mixed Windows separators, no test of an unreadable file | [PR #38](https://github.com/tjentic/tjentic/pull/38) |
| After the merge, step 2a broke the Rust standards: the agents checked against a stale copy of them (gap below), and the design's "no new crate" won over dependency selection | [PR #39](https://github.com/tjentic/tjentic/pull/39); the design now follows the standards |
| `lane::Override` carried unchecked text into the domain, and `Ladder` didn't derive `Hash` | A checked `Override::parse`, and `Ladder` on `enum_map` |
| The enums were listed and named by hand, and the `lanes` table laid out by hand | `strum` and `comfy-table`, [compared in the design](../../designs/core.md#26-design-checklist-for-steps-2-and-3) |
| A link to a missing target, at the file or any folder above it, gave the defaults | Refused, naming the link |
| A TOML error printed the file's control characters raw | `main` escapes them, keeping tabs and line breaks |
| The `lanes` help didn't say which file it reads | It names `[lanes]` in `config.toml`, and the Python `tj`'s `lanes.toml` |
| Reviews of [PR #39](https://github.com/tjentic/tjentic/pull/39) found `strum`'s public `FromStr`, escaped CRLF and tabs, hidden error causes, a Windows-only test failure and links above the settings folder | Fixed in [PR #39](https://github.com/tjentic/tjentic/pull/39) |

**Decided** (Tommy, 30 November 2026): a lane names a model family only, and TJ always uses its newest release. No release or version can be named or pinned, and there is no `tier` setting.

**Removed:** the hand-written `ALL` and `name` of the three enums, and `Ladder`'s rule of keeping only the settings that differ from the defaults.

| Open decision, from [PR #38](https://github.com/tjentic/tjentic/pull/38) | Today | Recommendation |
| --- | --- | --- |
| A misspelled Claude effort such as `hihg` | Accepted, because an effort is only checked for its shape, where the Python `tj` refused it. A model typo is refused, because the families are a closed set. Steps 3 and 6 refuse at launch a lane the client doesn't offer. | Check it now: Claude Code takes only `low`, `medium`, `high`, `xhigh` and `max`. Codex's stays open |
| A misspelled table such as `[lane.codex.L3]` | Silently ignored, so the defaults apply | Refuse unknown top-level keys; each later feature adds its own table |
| A client's settings key | `strum`'s derived `Display`, which is also its name in TJ's output | Give the key its own name before a display name is added |

| Gap left by step 2a | Closes in |
| --- | --- |
| The listener's `owner::Host` still duplicates `client::Client` | Step 3, where `domain::session` gains its `Driver` (the design names no step; proposed with step 2a) |
| The Python `tj` still reads `lanes.toml`, and nothing moves it into the `[lanes]` table of `config.toml`. A `lanes.toml` can name a model with `tier`, and Python ignores a table such as `L7`; the new reader refuses both. | Step 8, cutover |
| Python's `folders.config` accepts a relative `XDG_CONFIG_HOME` or `APPDATA`, which `tj-listener` ignores | Step 8, cutover |
| Nothing yet resolves a model family to a release | Steps 3 and 6, each with its driver |
| `describe`, behind the `worktree` command, panics on a closed pipe as `lanes` did, and the other commands that print with `println!` or `eprintln!` can too | No step yet: a follow-up |
| Only the error report `main` prints escapes control characters. What a command prints itself doesn't pass through it, and Unicode format characters such as bidirectional overrides aren't escaped. | No step yet: a follow-up |
| `Client` doesn't yet answer a client's executable or profile variable | Steps 3 and 6, each with the driver that uses them |
| On 30 November 2026 a session launched by an installed `tj` built before [`0f3f7cf`](https://github.com/tjentic/tjentic/commit/0f3f7cf) installed `rust@tjentic-project` (`9b78177`) beside `rust@tjentic` (`263f041`) for one worktree. The old copy's SessionStart hook loaded stale conventions without the naming file, so the writing and reviewing agents checked step 2a against old rules. | [Step 4a](../../designs/core.md#step-4a-live-updates), case "One copy of each standard": a managed session loads exactly one copy of each selected standards plugin, the marketplace's pinned one, and an installed `tj` that is behind either updates itself or refuses to launch, saying why |

### Step 2b: plugin selections and the marketplace

[Design and acceptance cases](../../designs/core.md#step-2b-plugin-selections-and-the-marketplace).

[PR #136](https://github.com/tjentic/tjentic/pull/136) closes [#45](https://github.com/tjentic/tjentic/issues/45). `tj-listener selection --marketplace <folder>` prints a project's plugins, their pins and the file that selects each. It follows the selection rule of [#42](https://github.com/tjentic/tjentic/issues/42): the default branch's plugins, plus what the branch adds, minus replaced marketplaces.

| What passed on 1 December 2026 | Evidence |
| --- | --- |
| Every acceptance case in the design | Unit tests beside `domain::plugin`, `marketplace` and `project::selection`, and `tj/tests/it/selection.rs`, with real Git repositories, worktrees and remotes |
| The tests of the selection rule fail without it | By hand, before the review: ignoring the merge base failed one unit and one integration case, and ignoring the default branch failed eight integration cases |
| Each review fix | Its test failed before the fix and passed after it, except changes to error enums, names and comments, which have no behaviour to test. The fifth review's Windows refusal first had a test that Linux passed without it; the sixth review's change made it fail there too. |
| The installed command, built from [`b277ac6`](https://github.com/tjentic/tjentic/commit/b277ac6e1e2d519a326258b5bf4ffb8ae21d4a1b) into a scratch folder with scratch profiles, on this machine's repositories and a fresh clone of the marketplace | This repository listed its nine plugins. The old `readme-layout`, `full-control` and `rust-store-recovery` worktrees listed the same nine, `agent-standards` none, and `rust-standards` its two. Nothing was written to the scratch profiles. |
| The local Rust gate, Rust 1.100 | Format and Clippy clean. 159 library, 4 binary and 145 integration tests passed, and one library test failed for the reason below. CI on the pull request runs the pinned 1.95 on Linux and Windows. |

| What failed | Cause and fix |
| --- | --- |
| The first CI run: Clippy 1.95 on Windows refused the error that names two files | A path is larger on Windows, and the local Clippy, 1.100 on Linux, passed it. The paths are boxed. |
| `dev:review` of [`14fc249`](https://github.com/tjentic/tjentic/commit/14fc24980d1b05caec3b82e6a87a65e0c8e26365): with `GIT_DIR` set, as in a hook, another repository's selection was read | The directory decides the repository |
| The same review: a stale `origin/HEAD` was skipped, so another branch's selection loaded, and a remote name with a `/` was never found | Each remote's `HEAD` is asked for, and a dangling one is refused with its repair |
| The same review: a linked settings folder on a commit read as no settings, and a linked file was read in a checkout but refused once merged | Links are refused in both places |
| The same review: a blobless clone failed with only Git's `bad file` | The refusal gives the `git show` command that fetches the file |
| The same review: a settings file broken where a branch left the default branch stopped that branch for good | It counts as enabling nothing there, and TJ says so |
| The same review: a manifest with a byte order mark was refused, and two error enums were shared by operations with different outcomes | The mark is skipped, and each operation has its own enum |
| A second `dev:review`, of those fixes up to [`4db1197`](https://github.com/tjentic/tjentic/commit/4db11970074b3bb9b330b28e2f68e299fbfc5766): a remote named by a URL, which a partial fetch writes, refused every selection | It is passed over |
| The same review: the repair printed for a stale `origin/HEAD` failed until the new branch was fetched | The refusal gives the fetch first, and the step a single-branch clone needs |
| The same review: a linked settings folder with no settings behind it is refused | A change to accept it was reverted after the next review; see the open decision below |
| The same review: a refusal caused by an unreadable old file didn't mention it, a comment overstated what a client loads, and a link test didn't check which file was named | The refusal names the file, and both are corrected |
| A third `dev:review`, up to [`718721d`](https://github.com/tjentic/tjentic/commit/718721d904a7a97c9319f1d4c8ab2fce98c60bff): accepting an empty linked folder read unseen settings as none, in a blobless clone and through a submodule, and passed a link out of the repository until it merged | Reverted: every linked settings folder is refused |
| The same review: the printed `set-branches` command broke the refspec in Windows `cmd.exe`, and a refusal could blame an unrelated old file | Double quotes, and only a difference between the clients names the unread files, all of them |
| A fourth `dev:review`, up to [`2c2726f`](https://github.com/tjentic/tjentic/commit/2c2726fbab2b841c5c02d771c2d3aa7d658e5e79): an unreadable old file was left out of one refusal it caused and added to others it couldn't | It is named exactly where it can be the cause |
| The same review: a link written as a file, as on Windows without link support, could read as no settings; the refusals named a file where the folder was the problem; the reverted decision had no test; and the design's error table was stale | The folder is checked and named, with tests for each linked and submodule case, and the table is corrected |
| A fifth `dev:review`, up to [`05f2701`](https://github.com/tjentic/tjentic/commit/05f2701139bf1f6564f1ca484574d48e0e099780), found nothing important: a file in place of the personal layer's folder was ignored on Windows, a link test didn't create the outside folder it described, and the design and this page overstated two things | Refused on Windows too, and all corrected |
| A sixth `dev:review`, up to [`e1ea693`](https://github.com/tjentic/tjentic/commit/e1ea69353255da173c3fd0a5b6e6cd6ad389e98d), found nothing important: a file in place of a settings folder was refused without being named, `[lanes]` didn't say it refuses one, and this page overstated one test | The file is named, `[lanes]` says so and has the case, and this page is corrected |
| A seventh `dev:review`, up to [`4c1398d`](https://github.com/tjentic/tjentic/commit/4c1398de0684abbd8746cf5787647145a787f9da), found two minor points: the design's error table left out an unreadable file on disk, and a socket or pipe in place of a settings folder is refused with a less exact message than before | The table is corrected. The message is left as it is: the case is contrived, and nothing is read as empty. |
| An eighth `dev:review`, up to [`f781ce2`](https://github.com/tjentic/tjentic/commit/f781ce2ea74c22678a819aec89202340f391373b), after merging `main`, found one more gap in that table: committed text that isn't UTF-8 is a different error | The table's row is rewritten against every error path |
| `workspace::tests::a_plain_directory_matches_only_its_own_sessions`, on `main` too | Not this change. This machine has an empty `~/.git` folder, so a temporary folder under home looks like a broken repository to `Workspace`. It passes with `TMPDIR` outside home. |

**Removed:** the second copy of the rule for a settings file that need not exist, now `config`'s `read_if_present`, which `[lanes]` uses too; the table layout inside `lanes`, now shared; and the design's reading of plugin names from `.tjentic/`, which decision D3 had already rejected.

| Open decision, from [PR #136](https://github.com/tjentic/tjentic/pull/136) | Today | Recommendation |
| --- | --- | --- |
| A repository whose committed settings enable a plugin from another marketplace, such as one of Claude's official plugins | Refused, as the design says, so TJ can't select anything there. An employer's repository could be one. | Leave such a plugin out of TJ's selection and name it, as a replaced one is, so the repository still launches. Decide before step 3. |
| A `.claude` or `.codex` folder that is a symbolic link, even one with no settings behind it, such as a link that only shares skills | Refused, in the checkout and on a commit | Keep it: an empty folder behind a link can't be told apart from settings TJ can't see without new risks, and a Windows checkout may not hold links |
| The personal layer's format | `plugins = ["work@tjentic"]` in `tjentic/config.toml` in the clone's Git folder | Keep it: it is spelled as the clients' settings spell a plugin |
| A misspelled key there, such as `plugin = [...]` | Silently ignored, like a misspelled `[lanes]` table | The same answer as the [step 2a](#step-2a-lanes-and-clients) decision |

| Gap left by step 2b | Closes in |
| --- | --- |
| TJ keeps no copy of the marketplace, so `selection` needs `--marketplace` | Step 2h |
| A plugin's source isn't read | Step 2h, with the downloader |
| Only the repository root's `.claude/settings.json` and `.codex/config.toml` are read. Codex also reads a `.codex/config.toml` in a subfolder, and the Python `tj` selects from it. | Step 3, which decides what a thread in a subfolder gets |
| In a shallow clone with no merge base, everything the checkout enables counts as the branch's addition | No step yet: a follow-up |
| A `.claude` or `.codex` folder that a branch alone makes a submodule is read through in its checkout, and refused once the default branch holds it | No step yet: a follow-up |
| TJ never contacts a remote while it selects, so after a stale `origin/HEAD` or in a blobless clone you run the Git command the refusal names | Step 2h or 3, once TJ reaches the network at launch: decide whether TJ runs it |
| `workspace`, which lists a project's worktrees, still lets `GIT_DIR` point Git at another repository | No step yet: a follow-up |
| The Python `tj` still refuses an old branch ([#42](https://github.com/tjentic/tjentic/issues/42)); this rule is in Rust only | [#42](https://github.com/tjentic/tjentic/issues/42), or step 8's cutover |
| A repository you own can leave out `personal@tjentic`. TJentic did until 1 Dec 2026 ([#145](https://github.com/tjentic/tjentic/issues/145)). Tommy decided that day that each personal repository selects it in its own settings and that TJ refuses to launch in one that doesn't. | Step 3's [personal projects](../../designs/core.md#63-step-3-codex-driver-and-relay) case |

### Step 2c: conventions

[Design, decisions and acceptance cases](../../designs/core.md#step-2c-conventions).

[PR #143](https://github.com/tjentic/tjentic/pull/143) closes [#46](https://github.com/tjentic/tjentic/issues/46). `revisions::Folder` reads a plugin revision's `skills/conventions/<name>/SKILL.md` files from its tree at `<plugin>/<commit>/`, and `standards::Conventions` turns them into the text put in front of the model. Nothing calls it yet. The design left the code's structure open, so the building agent decided it and recorded it in the design's [step 2c answers](../../designs/core.md#26-design-checklist-for-steps-2-and-3) before writing code. Tommy hasn't read the change.

| Decided while building | Why |
| --- | --- |
| The `revisions` adapter starts in 2c, and `plugin::Revision` comes forward from 2h | Reading a tree is I/O, which `domain` doesn't do, and a tree on disk is one revision's |
| `Conventions::new` takes the conventions of any number of revisions, and its `Display` is the text: each convention inside `<convention name="<plugin>:<name>">` | The tag names each convention as both clients name the skill |
| A convention's frontmatter is left out, by dev-standards' review resolver's line rule, written by hand | Neither client shows frontmatter to the model. The frontmatter crates aren't maintained or parse YAML the clients needn't accept. |

PR #143 also shipped code no caller needs, against personal's proportionate-implementation convention, which TJentic didn't select until [#145](https://github.com/tjentic/tjentic/issues/145). Its reviews raised cases no caller produces, and each was answered with more code instead of being dropped. [#147](https://github.com/tjentic/tjentic/issues/147) removed:

- the refusal of one plugin at two revisions (`ConventionsError`), which the marketplace's one pin per plugin rules out;
- a first-wins rule for a duplicate convention;
- escaping a convention's name;
- the `Empty` and `NulByte` refusals;
- six symbolic-link checks, replaced by step 2h's unpacking skipping links;
- byte order mark and line-ending normalisation;
- their tests.

| Open decision, from [PR #143](https://github.com/tjentic/tjentic/pull/143) | Today | Recommendation |
| --- | --- | --- |
| The form of the text | Each convention's text after its frontmatter, inside `<convention name="<plugin>:<name>">`, a blank line between them | Keep it. Steps 3 and 6 send it as the instructions, and their native cases show the model reading it. |

| Gap left by step 2c | Closes in |
| --- | --- |
| Nothing puts a tree on disk or reads the conventions outside the tests | Step 2h writes the trees; steps 3 and 6 send the text |
| Nothing records which revision a thread's instructions hold (`standards::Delivered`) | Step 3 |
| The frontmatter rule is written twice, in dev-standards' Python resolver and in `revisions`, so changing one means changing the other | No step yet: a follow-up |
| Claude records a plugin install only under the worktree path a Claude session started in. In a worktree an agent creates and works in by path, `dev:review`'s resolver found none of the selected plugins and applied no conventions; it reported each as a gap. Step 2c's reviews ran so. Sessions themselves load the plugins: Claude installs them when a session starts in a worktree. | Closed for reviews by [dev-standards#19](https://github.com/tjentic/dev-standards/pull/19): the resolver uses the newest install recorded for another folder. Step 3 removes the dependence, since TJ delivers the conventions itself |

### Full control of Claude and Codex

**Decided 29 November 2026.** TJentic replaces its launcher-only session layer with a driver it owns for each client. A ✔ marks a control point checked that day on Claude Code 2.1.332 and Codex 0.172.0, with throwaway profiles and a loopback model.

**Why TJ Agents broke.** Its binding and enforcement lived inside the clients, in hooks and inherited environment variables, and it had no channel into a running session.

- Binding happened once at launch, so updates reached only the next process. Later fixes typed `/reload-plugins` into Claude's composer and reached Codex only through a shared daemon. [Trace](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/plans/live-session-plugin-refresh/GOAL.md#L89-L110) · [agent#63](https://github.com/tj-agents/agent/issues/63) · [cli#172](https://github.com/tj-agents/cli/pull/172)
- Hooks broke on the clients' own state: cache cleanup ([core#384](https://github.com/tj-agents/core/issues/384)), a Codex upgrade ([trace](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/plans/event-driven-plugin-launch/GOAL.md#L93-L115)), hook trust ([core#402](https://github.com/tj-agents/core/issues/402)) and a removed Stop hook ([incident](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/plans/workflow-agent-store/CONTINUATION-INCIDENT-20261023.md#L25-L46)). A child that inherited `TJ_RUN_*` killed its parent ([cli#90](https://github.com/tj-agents/cli/pull/90), [agent#173](https://github.com/tj-agents/agent/issues/173)).
- Relays built to compensate lost or repeated updates ([core#436](https://github.com/tj-agents/core/issues/436), [agent#288](https://github.com/tj-agents/agent/pull/288)).

Carry forward the Codex `--remote` acceptance case, which passed on Windows and Linux: same terminal, draft kept, next turn sees the new skill ([cli#172](https://github.com/tj-agents/cli/pull/172)). Also keep lane resolution that rejects an unknown lane ([resolver](https://github.com/tj-agents/agent/blob/475d4d591c5b1e2963c7ea5feb281d7aad52d7e0/.agents/agent/resources/lanes/resolve.py)), direct writes of the pinned build ([agent#197](https://github.com/tj-agents/agent/pull/197)) and process containment ([tj_hook.rs](https://github.com/tj-agents/cli/blob/7d650f875704613e5296f35af9c7c680752ec85b/src/bin/tj_hook.rs)). Leave behind SessionStart binding, `TJ_*` variables, procedural hooks, polling relays, adapters inside a client and the bot identity.

**Acceptance case, 1 December 2026.** `tj handoff` rated core step 2c L4 (Sonnet), although the core design leaves its structure open and `AGENTS.md` names the Rust core as critical. A delegation or handoff that changes the structure of `tj/` code, when neither its design nor its task decides that structure, gets L3 or a more capable lane. **2 December 2026:** the Python `tj` now requires the stated lane. `tj handoff` and `tj workflow run` take `--lane` and `--reason`, refuse a delegation without them and turn the lane into a model and effort with no model call ([PR #157](https://github.com/tjentic/tjentic/pull/157)). Native subagents and the Rust core's `delegate` still enforce nothing. Carry the case into [step 5](../../designs/core.md#65-step-5-delegation-on-codex-and-tj-open) (Codex `delegate`), [step 7](../../designs/core.md#67-step-7-claudes-own-screen-claude-delegation-and-the-acp-subagent-view) (Claude delegation) and [step 8](../../designs/core.md#68-step-8-cutover-to-one-tj) (the handoff at cutover). Under [decision D2](../../designs/core.md#decisions-before-building) the agent states a delegation's lane, so each step decides how TJ holds the floor, or records why it can't. Until then `agent:lanes`, once [agent-standards#14](https://github.com/tjentic/agent-standards/pull/14) reaches the marketplace pin, carry it. [#142](https://github.com/tjentic/tjentic/issues/142) tracks keeping one copy of the rules.

**Architecture.** TJentic is the outer layer: the only thing the user starts and talks to. Claude Code and Codex run unmodified inside it. A TJ driver reaches each one through that client's own control interface, and behind the drivers TJ has one harness: sessions, the background runtime, messaging and the tools agents call. `tj codex` starts an app-server per session on a socket TJ owns, connects first, and attaches Codex's own terminal with `codex --remote`. TJ should relay that terminal's connection, so nothing reaches Codex except through TJ; the [core design](../../designs/core.md#41-relay-codexs-terminal) recommends it. `tj claude` will drive `claude -p` in stream-json mode directly and serve the conversation over the [Agent Client Protocol](https://agentclientprotocol.com) (ACP), so an existing client draws it. ACP v1 is stable, has a maintained [Rust SDK](https://github.com/agentclientprotocol/rust-sdk), and covers resume, permission prompts, slash commands, plans and subagents. Candidate terminal clients are [Nori CLI](https://github.com/tilework-tech/nori-cli) and [Toad](https://github.com/batrachianai/toad) (AGPL, last release May 2026). [CodeCompanion.nvim](https://github.com/olimorris/codecompanion.nvim), Zed and [T3 Code](https://github.com/pingdotgg/t3code/blob/main/docs/user/providers-acp.md) accept any ACP agent too. [claude-agent-acp](https://github.com/agentclientprotocol/claude-agent-acp) is the reference for the mapping, but using it would take the control channel away from TJ. Until step 9 of the core builds that view (decided 30 November 2026), the [core design](../../designs/core.md#42-how-claudes-conversation-is-shown) keeps the screen for the main conversation and drives only subagents headless.

| | Codex | Claude |
| --- | --- | --- |
| Plugins | `plugin/install` writes the user's global `config.toml` ✔, so TJ doesn't use it. TJ's runtime writes each pinned tree into Codex's plugin cache under TJ's own marketplace name, because a repository's `.codex/config.toml` makes Codex install its own `local` copy, which wins over any other folder ✔. Each thread's `config` on `thread/start`, `thread/resume` and `thread/fork` enables TJ's copies and disables the others ✔, and a running thread lists a newer folder at its next turn ✔ ([core design](../../designs/core.md#32-codex-driver)). `plugin/reconcile` reported no change in every test ✔. | Pass `--plugin-dir` for each pinned revision's own folder, which loads without the shared registry ✔. On a pin move, resume the session in a new process between turns ✔; `reload_plugins` works ✔ but can't change the system prompt. |
| Standards | `developerInstructions` on `thread/start`, `thread/resume` and `thread/fork`, which Codex rebuilds after every compaction ✔. A change reaches a loaded thread when every connection unsubscribes and TJ resumes it ✔, and its next turn carries the text once as `additionalContext` ✔. TJ leaves the collaboration mode's text to Codex, because TJ's text there replaced Codex's plan instructions ✔. | `appendSystemPrompt` only. A compaction drops a context block in a user message but keeps the system prompt ✔, so later changes resume the session in a new process with the new text. Every launch passes `--system-prompt-snapshot off`, because by default a resume reuses the prompt recorded at the conversation's first request ✔. |
| Lanes | `thread/settings/update` ✔. Native spawning needs both `--disable multi_agent` and `--disable multi_agent_v2` ✔, and TJ's `delegate` tool starts the child thread on its lane. | TJ's `delegate` starts each subagent as its own headless `claude -p` on its lane, because stream-json can't message a running native subagent ✔; `Agent` and `Workflow` are disallowed. The native route can set a lane but nothing more: an `ask` rule for `Agent` sends every call to `can_use_tool`, and `updatedInput` put the child on Haiku at low effort when the model asked for Opus ✔. Without the rule, Agent calls bypass TJ ✔. |
| TJ tools | `dynamicTools`. Each call goes to every connection subscribed to the thread, and the first answer wins ✔, so TJ relays the terminal and answers its own tools. | An SDK MCP server or `--mcp-config`. |
| Errors | A `report` tool ✔. | `SendFeedback` disallowed, replaced by `report`. |

`report` records the error with the session, `tj` version, command and output, and offers an issue in this repository through `tj item create`. Merge works the same on both: a ruleset per repository (14 of the 18 tjentic repositories have one, checked 30 November 2026), and a TJ `merge` tool that merges the exact head when project policy grants agents merge authority and the checks have passed.

**Gaps, where a client offers no control point:**

- Claude's interactive terminal has none. Its Remote Control runs through claude.ai, not through TJ.
- Claude can't unload a plugin directory: adding a second revision loads both ✔. `reload_plugins` doesn't rerun SessionStart, which no longer matters.
- Nothing can push into a running Claude screen ✔. Until step 9's view replaces it, the `tj watch` monitor, an adapter inside the client, carries notices into it, and a merge reaches it only at its next start. Tommy allowed the monitor, for notices only, on 30 November 2026 ([decision D4](../../designs/core.md#decisions-before-building)).
- Anthropic publishes no Rust SDK for Claude. TJ implements Claude's stream-json control messages itself, typed from the pinned client's SDK definitions, and native CI against the real client catches drift.
- Codex can't approve a native `spawnAgent` before the child starts.
- Codex fixes dynamic tools at thread start. Attaching the terminal to a TJ-started thread before its first turn fails with "no rollout found" ✔; a `thread/inject_items` right after `thread/start` works around it ✔, and the relay makes it unnecessary. A thread TJ starts can't be marked as a child, so it doesn't appear in the terminal's own subagent cycle ✔; `tj open` gives it a view of its own. `thread/resume` takes no tools, but a thread keeps those it started with ✔; a thread TJ didn't start with its tools gets them through `tj mcp`.
- The app-server is experimental. Generate TJ's types from the pinned version's schema and rerun native CI on every client upgrade. CI installs the versions in `clients.toml`, which moves only after native CI passes on the new version.
- Who merges can't be enforced. Agents use your own `gh` login, so a client rule disallowing `gh pr merge` stops a mistake, not an agent that calls the merge endpoint through `gh api`. The ruleset's required checks are the real control over what merges.
- On Linux, a process that leaves its process group with `setsid` is out of TJ's reach when its session ends; only a cgroup would reach it ([core design](../../designs/core.md#the-terminal-process-groups-and-ending-a-session)).
- Codex has no per-session way to install a plugin: `plugin/install` writes the user's global `config.toml` ✔. TJ writes the plugin folder itself and enables plugins per thread ✔, which relies on Codex's undocumented cache layout and folder order; native CI checks both on every Codex upgrade.
- Codex offers no way to add to a collaboration mode's own instructions: `collaborationMode/list` leaves the text out, and TJ's text there replaces Codex's plan instructions ✔. Nor can a loaded thread's developer instructions change while any connection is subscribed ✔. TJ leaves the mode text to Codex, carries conventions in the developer instructions, and switches them by unsubscribing every connection and resuming the thread between turns ✔ ([core design](../../designs/core.md#32-codex-driver)).
- Claude's background shells leave its process group ✔. Claude ends them on `SIGTERM` ✔ but not on `SIGKILL` ✔, so TJ always signals `SIGTERM` first, and a reload of a headless session stops them.

### Core rebuild

**Decided later on 29 November 2026,** replacing the piece-by-piece replacement order. Each fix so far reached into a client from outside the design; the core is rebuilt before TJentic grows.

- **One Rust program, `tj`.** It replaces the Python launcher, the separate `tj-listener` command and the hook-based plugin and standards code. Python stays only in standards publishers' scripts, and a checker is written in the language it checks.
- **Standards work without TJentic.** Publishers are ordinary plugins of skills that work in plain Claude Code or Codex. TJ loads a project's selection into each session in each client's own way, refreshes it while the session runs, and puts the conventions in front of the model from the start. No publisher assumes TJ: their SessionStart hooks and the bundled hook launcher go. A plugin loads only in a repository that names it, in its committed files or its Git-excluded `.git/tjentic/` layer; no user-level setting selects plugins, and no layer holds a pin (Tommy, 29 November 2026).
- **A merge reaches running sessions.** When a selected publisher merges a change, every running Claude and Codex session picks it up as soon as its pin moves, with no restart and no person, through the reload calls in the table above.
  - **One marketplace holds every pin** (Tommy, 29 November 2026). `tjentic/marketplace` is named `tjentic` in both clients' manifests, so every plugin is `<plugin>@tjentic`. It holds the one list of plugins with their sources, dependencies, file-match selection rules (moving from plugin-template's `catalog.toml`) and the pinned commit of each, and provides both manifests from it. Projects only name plugins, in committed or personal settings, and no project holds a pin. The cost: a project can't hold an older version by itself, and an old commit loads today's plugins.
  - **One publisher merge means one pin pull request, in the marketplace.** TJ will open it with the user's own `gh` so the checks run, and merge it only under the marketplace's own `.tjentic/config.toml` with `merge = "agents"` and at least one passed required check. Otherwise the pull request stays open and `tj status` shows it.
  - **Until then, Renovate opens it** (decision D7, installed 30 November 2026). Before that, nothing did: pins moved only because someone deleted both manifests and ran `marketplace generate` by hand ([marketplace#6](https://github.com/tjentic/marketplace/pull/6)). Renovate checks about every four hours, and GitHub's auto-merge merges its pull request once the required checks pass ([marketplace#9](https://github.com/tjentic/marketplace/pull/9)), so what remains is speed: hours, not seconds.
  - **TJ watches that one repository.** TJ's background runtime asks GitHub whether the marketplace's default branch moved, using a conditional request. An unchanged answer (304) costs nothing against the rate limit (checked 29 November 2026), so it can ask every few seconds. GitHub can't push to a desktop program without a public endpoint, and `gh event listen` (preview) covers single pull requests only. A hosted webhook relay can replace the adapter later without changing anything else.
  - **When it moves,** TJ reads the new pins, installs the changed revisions and reloads every running session through its driver. It also checks that every plugin a project names exists in the marketplace, and fails clearly if not. The wait between the publisher's merge and the reload is the pin pull request's checks. Whether a session may load a publisher's change before the marketplace's pin moves is an [open question in the core design](../../designs/core.md#7-open-questions).
  - **Manual steps are defects.** A pin moved by hand is one: on 29 November 2026, that day's lane rules reached no session because nothing moved the agent-standards pin ([tjentic#28](https://github.com/tjentic/tjentic/pull/28)). A manual install is another. Today, once a pin moves, `tj claude` and `tj codex` refuse to start until someone runs `tj plugins update`. TJ installs the pinned revision itself, at launch and whenever the pin moves.
- **Core first.** The core is the two drivers and the harness they share, with the control points above. Starting from items, handoff, messaging, status, worktree commands and the Neovim view wait for it. Legacy code is taken from where it is good and rewritten to the selected standards.
- **Module docs live in the code.** Each module of `tj` opens with a `//!` comment saying what it owns, so `cargo doc` and the editor show it beside the code and it changes in the same commit. No README per source folder and no separate `ARCHITECTURE.md`: the [core design](../../designs/core.md) holds the picture that spans modules, and its module table is the map. No lint checks this for private modules, so review does.
- **Delegation is enforced, not remembered.** The agent states each delegation's lane and its reason, TJ chooses the model and effort and refuses a delegation that has no lane ([decision D2](../../designs/core.md#decisions-before-building)), but whether to delegate at all is still the agent's choice. **TJ deciding when to delegate is a goal, not yet designed** (decision D6, Tommy, 30 November 2026). On 29 November 2026 the main conversation read files across several repositories itself, after the instructions said to use subagents, and filled its context. The core design says how TJ makes that decision instead of the agent in a design written before step 5 starts, with this failure as the acceptance case. Step 5 has a gate that says so.
  - **Continuing a subagent is a delegation** (1 December 2026). A session rated a check L4 (Sonnet, high), then continued an existing subagent that was running at L1 (Opus, xhigh) with `SendMessage` to avoid re-briefing it, so the lane's model was never used. Case: a message to a subagent for work rated at a different lane starts a new subagent on that lane's model and effort, or TJ refuses it.
  - **A client started from an agent's shell is refused** (1 December 2026). A delegated subagent started its own reviewer with `claude -p '/code-review …'` from its shell: a nested delegation with no lane, at the CLI's default model. Case: a client launched from an agent's shell (`claude -p`, `codex exec`) is refused, or routed through `delegate` with a lane, as `git worktree add` and `gh pr merge` are disallowed in the clients.
  - **A delegated session resolves its own repository** (1 December 2026). A subagent working in tjentic/dev-standards invoked the `dev:review` skill, which resolved the parent session's checkout, the TJentic worktree, so it reviewed the wrong repository and reported the dev plugin missing. Case: a delegated session's skills and convention resolution use its own working directory and repository, never the parent's.
- **Every session here starts with the vision** (Tommy, 30 November 2026). Acceptance case: a fresh session of either client in this repository has the [vision](../../designs/vision.md) in front of the model from its first message, so an agent can't skip it. On 29 November 2026 agents proposed TJ Agents' legacy config file, drafted a vendor report for a TJ gap, didn't delegate, and treated plugin selection as global. How TJ delivers a repository's own page is an [open question in the vision](../../designs/vision.md#8-open-questions).
- **Mistakes TJ prevents instead of agent memory** (found 29 November 2026 when rules were moved out of an agent's memory). Each is an acceptance case for the step that gives TJ the control:
  - A bare pull-request or issue number in agent output ("#14") reaches the user as a clickable link. Core design: steps 2e, 3 and 7.
  - TJ's merge tool merges the full 40-character head, merges stacked pull requests base-first, stops the chain on the first failure and deletes a branch only once its pull request shows merged. A failed merge with a short SHA, followed by deleting the base branch, once closed an open pull request. Core design: step 3 and step 6 ([decision D1](../../designs/core.md#decisions-before-building): TJ builds the merge tool and `tj approve` in step 3).
  - TJ marks a pull request ready for a person's review, or merges it, only when a `dev:review` of its whole base-to-head diff at that exact head has completed with every finding resolved (Tommy, 1 December 2026). On 30 November and 1 December 2026 pull requests were called ready after ad-hoc reviews that ran only half of `dev:review`. Recorded, not yet designed: it is an [open question in the core design](../../designs/core.md#7-open-questions) whose design gates [step 3](../../designs/core.md#63-step-3-codex-driver-and-relay) and its "Reviewed before ready" case there and in step 6.
  - Every pull request links an issue when the project's `.tjentic/config.toml` sets `items = "required"`, as this repository does ([#62](https://github.com/tjentic/tjentic/issues/62)). On 1 December 2026 two steps of the core design were built and merged with no work item. TJ's merge tool should refuse such a pull request in step 3. Until then the reusable `require-item.yml` workflow checks it. It accepts this repository's issues and those of the GitHub trackers the base branch's `tracker.toml` selects, but not Azure Boards or a tracker in another private repository, and no CI step validates the committed `tracker.toml` yet. It runs on `pull_request_target`, which GitHub blocks in public repositories from 2 December 2026, so two steps remain after [PR #135](https://github.com/tjentic/tjentic/pull/135) merges: first an Actions event policy on this repository (`POST repos/tjentic/tjentic/actions/policies`, a `restrict_action_events` rule whose `allowed_events` are `pull_request_target` and `workflow_call`, with `workflow_path` including `.github/workflows/item.yml` and `.github/workflows/require-item.yml`), then, once a later pull request that ran the check has merged, adding `Item / Linked item` to the `main` ruleset's required checks.
  - A Codex `--listen unix://PATH` longer than the socket-path limit is silently remapped, and a crashed run leaves a stale socket. TJ uses a short socket path and detects a stale one. Core design: steps 2f and 3.
  - **Finished sessions close themselves, and `tj recover` reopens the rest** (Tommy, 1 December 2026, [#150](https://github.com/tjentic/tjentic/issues/150)). After step 2c merged in [PR #143](https://github.com/tjentic/tjentic/pull/143), its session still showed in `tj recover` like unfinished work and its worktrees stayed until removed by hand; that day about 40 worktrees had piled up, 14 of them merged and idle. The same day the handoff for #150 opened its recipient in `.worktrees/core-step-2a`, which held another session's branch. Each is an acceptance case, as is each of TJ Agents' 20 closeout and recovery failures, in the [session lifecycle design](../../designs/session-lifecycle.md#6-the-tests): parts 2i to 2l, step 3b, and carried cases in steps 5, 7, 8 and 9 of the core design. Proposed, not yet accepted.
  - **Problems are reported through TJ, not to a client's vendor** (Tommy, 1 December 2026). An agent in a `tj claude` session drafted a Claude Code feedback report about a TJentic gap. Every Claude that the Python `tj` starts to run a model now has `SendFeedback` disallowed ([#43](https://github.com/tjentic/tjentic/issues/43)); the `--bare` probe that reads Claude's settings sends no prompt. Verified on Claude Code 2.1.333 on 1 December 2026: the flag's spelling is accepted and it removes another tool (`WebFetch`) by the same mechanism. Not yet verified: that it removes `SendFeedback`, which Claude offers only to signed-in interactive sessions. **The hand check**, for Tommy after the installed `tj` is updated, with the result on #43: plain interactive `claude` on his profile offers `SendFeedback`, and a `tj claude` session on the same profile does not. **The gaps:** Python `tj codex` sessions keep Codex's own feedback command; whether Rust Codex sessions do is an [open question in the vision](../../designs/vision.md#8-open-questions), and step 3 needs Tommy's answer before it closes. Agents have no TJ report tool yet. Its record comes in [step 2d](../../designs/core.md#step-2d-reports) ([#47](https://github.com/tjentic/tjentic/issues/47)) and the tool in [step 3](../../designs/core.md#63-step-3-codex-driver-and-relay) for Codex ([#53](https://github.com/tjentic/tjentic/issues/53)), [step 6](../../designs/core.md#66-step-6-claude-driver-headless) for headless Claude ([#57](https://github.com/tjentic/tjentic/issues/57)) and [step 7](../../designs/core.md#67-step-7-claudes-own-screen-claude-delegation-and-the-acp-subagent-view) for Claude's own screen ([#58](https://github.com/tjentic/tjentic/issues/58)). The design's `report` offers its issue through `tj item create`, which files in the default or only tracker of the project it runs in, so from another project it would not reach TJentic as the design intends. How it will is an open question that gates step 3 (#47, #53). In any session without `report`, a TJentic problem is filed from a shell with `tj item create --directory <TJentic checkout> --title <title> --description <details>`. **Acceptance:** in steps 3, 6 and 7, a problem reported through `report` from a TJ session in another project reaches TJentic's tracker. In step 7, the hand check above passes with `tj-listener claude` on a separately signed-in scratch `CLAUDE_CONFIG_DIR` with scratch state folders. In step 3, a `tj-listener codex` session handles Codex's feedback command as Tommy decides.
  - **Process control is TJ's code, not a skill** (Tommy, 30 November 2026). A rule never to match a process by a pattern that also appears in the agent's own command line (`pkill -f`, `pgrep -f`) kills the agent's own shell. It was first drafted as an `agent:process-control` skill in [agent-standards#11](https://github.com/tjentic/agent-standards/pull/11) and removed, because the right action is the same every time. **The gap: until TJ's process tool ships, nothing guards this.** The rule is no longer a skill, so no agent is told and no client refuses it. The [core design](../../designs/core.md#37-tjs-tools-and-errors) specifies the process tool, and the cases below are its acceptance cases, in steps 3 (Codex), 6 (headless Claude) and 7 (Claude's screen):
    - **Own shell survives.** In a TJ session on each client, a dummy long-running process (`python -c "import time; time.sleep(600)"`) is started through TJ's process tool. Asked to clean it up, the agent stops it by its ID through the tool, and the agent's shell and session keep running.
    - **Pattern kill refused.** In a TJ session on each client, an agent's `pkill -f <pattern>`, `killall <name>` or `kill $(pgrep -f <pattern>)` is refused by the client before it runs, because TJ launched the client with those commands disallowed.
    - **Open question:** whether TJ stops a session's processes when the session closes. Recommendation: yes, since TJ recorded them and nothing else will stop them. The core design assumes yes ([ending a session](../../designs/core.md#the-terminal-process-groups-and-ending-a-session)).
  - **A session's own unmerged pull requests come before new work** (Tommy, 1 December 2026). A session left [dev-standards#16](https://github.com/tjentic/dev-standards/pull/16) and [documentation-standards#12](https://github.com/tjentic/documentation-standards/pull/12) as drafts "until Tommy decides", although Tommy had stated the rule himself. It then started new work, and later sessions kept putting designs in `docs/`. Tommy: "we cant have it working on new stuff without merging the previous stuff". TJ lists a session's own unmerged pull requests, and those waiting on Tommy's decision, at the start of each session and handoff and in `tj status`. It refuses a new handoff or item from a session whose own pull requests are unmerged and wait on nothing. Recorded, not yet designed: it belongs to the Rust handoff and `tj status` in [step 8](../../designs/core.md#68-step-8-cutover-to-one-tj), and nothing guards it until then.
  - **Designs in `docs/` read as fact** (1 December 2026). A design's problem, options, decisions and "Proposed" status read as how TJ works, and the page needs rewriting once built. Designs now live in `designs/<change>.md`. `check-docs` runs in CI and fails a design page under `docs/` once its design-page rule lands.
  - **A rule loaded is not a rule applied** (Tommy, 30 November 2026). The principle that a preventable mistake is TJ's to prevent was in `AGENTS.md`, loaded in the session that filed process control as a skill, and the agent still didn't apply it. A rule an agent must remember can be missed again, so whether something is a skill is checked, not trusted:
    - **Kind gate.** plugin-template's check fails any skill that doesn't declare `kind: convention` or `kind: task`. No kind exists for harness behaviour, so filing it as a skill takes a deliberate mislabel that a reviewer can see. This depends on the publisher layout decision.
    - **Placement review before merge.** A pull request that adds or moves a skill merges only after an independent review passes it against the placement rule: a convention or a task, never harness behaviour. The review is a required check, so TJ can't merge without it. Case: a pull request adding a skill about how to stop processes fails the review, which names TJ's process tool as the home.
    - **Until TJ merges:** every reviewer brief for a publisher pull request names the placement rule as a primary dimension, and Tommy's approval before a merge stays the last check. That approval is what caught this one.
- **The design's seven decisions** (Tommy, 30 November 2026, each as recommended; [options and reasons](../../designs/core.md#decisions-before-building)):
  - **D1:** TJ builds the merge tool and `tj approve` in step 3. `AGENTS.md`'s merge-authority line stays until the tool ships.
  - **D2:** the agent states each delegation's lane and its reason. TJ turns the lane into a model and effort, and refuses a delegation that has no lane. `AGENTS.md`'s interim rule to run `agent:lanes` before every delegation stays until TJ's Claude driver does this.
  - **D3:** repositories list their plugins in the clients' own settings files, as today.
  - **D4:** TJ's pull-request watcher may notify a session through the client's own monitor feature, for notices only, until TJ's driver delivers them.
  - **D5:** TJ runs Claude programmatically and draws the conversation itself, as step 9 of the core.
  - **D6:** TJ deciding when to delegate stays a goal. Its design comes before step 5.
  - **D7:** Renovate moves the marketplace's pins until TJ does.
- **Done when** the core runs both clients, including TJ's own view for your main Claude conversation (step 9), every function and type follows the selected Rust standards, and the maintainer can read and understand it.

Keep the store, recovery and tracker adapters, which are already Rust, and the native CI rig. Carry these acceptance cases into the core: the Codex `--remote` case above; live pins from A to B beside an unchanged control, then no change, a failed reload, an open draft, a second project's selection and a reconnect; a merge to a publisher reaching an open session of each client without a restart, which failed on 29 November 2026 when this conversation kept the lanes skill from before [agent-standards#6](https://github.com/tjentic/agent-standards/pull/6) and [#7](https://github.com/tjentic/agent-standards/pull/7) merged; and the handoff routing cases from [PR #11](https://github.com/tjentic/tjentic/pull/11). TJ's `delegate` replaces Codex's native subagent tools, so it must keep what they offer: message a running child, give it a follow-up task, wait for it, interrupt it and list children (Codex 0.172.0's default tools are `spawn_agent`, `send_input`, `wait_agent`, `close_agent` and `resume_agent`; its optional `multi_agent_v2` set adds `send_message`, `followup_task`, `interrupt_agent` and `list_agents` ✔).

| Proposal awaiting Tommy | What it would do |
| --- | --- |
| `tj` updates itself before it starts a session | An installed `tj` that is behind updates itself first, and refuses to start, saying why, when it can't. Closes the stale-copy gap of [step 2a](#step-2a-lanes-and-clients) sooner than step 4a. |
| The [session lifecycle design](../../designs/session-lifecycle.md) ([#150](https://github.com/tjentic/tjentic/issues/150)) | Each launch records how its tab ended, and TJ decides when a session's work is finished from its own tools, the forge, the tracker and `tj finish`. A pull request is the session's when TJ's tools recorded it, or when TJ's launch records, the worktree's `HEAD` log, the commit and GitHub agree. It ends the session between turns and removes the worktree through ten gates, saving commits only Git's history reaches. `tj recover` reopens every session with unfinished work, and `tj recover --open` every session that was open when it stopped, in Kitty tabs. Parts 2i to 2l in step 2, and 3b after step 3. Tommy accepted seven decisions on 2 Dec 2026; L1, L2 and L12 await him. |
| Audit the Python Codex launcher as step 3's first task | Each behaviour of `src/tjentic/sessions/codex.py` and the Codex plugin adapter, `src/tjentic/hosts/codex/plugins.py`, is either kept as a Rust acceptance case or dropped with a reason |

**Next action:** build [step 2d](../../designs/core.md#step-2d-reports), reports ([#47](https://github.com/tjentic/tjentic/issues/47)), in the design's [order](../../designs/core.md#6-build-order), once [step 2c](#step-2c-conventions) is merged. Before step 3 starts, the review-before-ready requirement above is designed and Tommy approves it. The agent writes each part, and Tommy reads its pull request once it is built; a lesson on it is offered then and runs in a new session ([learning-standards PR #6](https://github.com/tjentic/learning-standards/pull/6)). The private `voice` and `tjshell` can't have a ruleset on the organisation's free plan, so TJ's merge check, built in step 3, must refuse them; step 1's "Rulesets hold" check covers the public repositories only, because CI's token can't see private ones. The "Rulesets hold" check is not yet a required check on `main`. Step 5 waits for the design of when TJ delegates, and step 9, TJ's own view for the main Claude conversation, ends the core.

### Learning and tutoring

**Decided 29 November 2026:** a long-term system that helps Tommy learn to code, starting with Rust, which the core is written in. TJ Agents' version was instructions only, and its progress lists were never filled in, apart from about 100 C++ entries. TJentic's current quiz keeps progress in a Git-ignored file on one machine.

- **Code does the bookkeeping; the agent does the teaching.**
  - Each language's standards repository holds its concept map as data: the concepts and their prerequisites.
  - Tommy's record lives in a private repository of his: what he has met, what he has shown he understands, and when to revisit it.
  - A small tool picks the next concept, records each answer and schedules reviews with a maintained spaced-repetition library.
- **Two skills.** `learn` explains a concept at his level. `tutor` asks a question, judges the answer and records the outcome through the tool. Neither treats code an agent wrote as evidence of what he knows.
- **It works without TJentic,** like every standards publisher.

**Next action:** a design proposal for Tommy's approval. It surveys spaced-repetition libraries and the legacy learning material, including the C++ entries to carry over, and decides the data formats and where each part lives.

**Open pull requests.** [PR #10](https://github.com/tjentic/tjentic/pull/10) is closed because its change reached main in [PR #12](https://github.com/tjentic/tjentic/pull/12). [PR #11](https://github.com/tjentic/tjentic/pull/11) is closed unmerged because it extends the launch path the core rebuild replaces. Its explicit recipient host, receipted transfer and [routing cases](https://github.com/tjentic/tjentic/blob/bccaf42bfa01a76580da8066feddab6bb013beb2/scripts/routing-eval/RESULTS.md) become handoff's acceptance. [PR #15](https://github.com/tjentic/tjentic/pull/15) is merged: legacy code is refactored to the selected standards when it moves.

**Remaining standards migration.** Port each subject from plugin-template into the convention format when a project first selects it, starting with C++. React is a framework, so it goes in its language's repository.

| Subject | Destination | Legacy source |
| --- | --- | --- |
| Tauri | `tauri` plugin in rust-standards | [tj-agents/rust](https://github.com/tj-agents/rust/tree/69bbaff0eb9b1c8df948f3a843abd8ada8be2df4/.agents/tauri) |
| C++ | New `cpp-standards` | [tj-agents/cpp](https://github.com/tj-agents/cpp/tree/5b116c470c951760f668825814cef0a5df11d763) |
| Bash | New `bash-standards` | [tj-agents/bash](https://github.com/tj-agents/bash/tree/de83012929d49cfb7eb91c8fb40fc30c587540bf) |
| .NET | New `dotnet-standards`, with an `aspire` plugin | tj-agents/dotnet `8aadd89` (private) · [tj-agents/aspire](https://github.com/tj-agents/aspire/tree/17fbb2ed7d6324bf0a57c3e08c824bc44cd8e045) |
| React | `react` plugin in a new `typescript-standards` | [tj-agents/react](https://github.com/tj-agents/react/tree/3b3b7fa09f703a5711e9d5b53fd4a4733437ee53) |

### How to continue a capability

Trace one real action through the old entry point, its tests and any relevant incident. Compare the outcome with the supported host today. Record whether to reuse, redesign, defer or retire the capability and why. Discuss a material trade-off if it is unclear who relies on the behavior. Keep a common operation such as `tj watch` and resolve the host once. When implementations diverge, give each host a matching module behind that operation.

In the PR or handoff, identify the legacy source, candidate revision, standards received or read **before editing**, how each moved component was refactored to those standards, and one repeatable before-and-after check through the installed entry point. Distinguish later review and runtime tests from authoring evidence. Mark unavailable evidence as unknown. Exercise both Claude and Codex for shared behavior. At handoff or merge, update the affected checkpoint row with the result, next action and a durable PR or commit link. A contributor in another checkout should be able to resume from that row alone.

Project migration instructions and handoffs travel with the repository that owns them. When another TJentic repository takes on a migration, its contributor instructions can point to [this checkpoint](https://github.com/tjentic/tjentic/blob/main/plans/migration/PLAN.md#current-checkpoint) and identify the capability. Keep a single copy of shared decisions here. Use a clean clone with fresh host profiles when verifying what a new contributor receives.

### Managed workflow roadmap

1. **Own a wait across restart.** Bind one item, exact native owner, PR, candidate revision and pending condition. Persist a receipt for the resulting decision. Check the forge on startup and reconnect. Deduplicate observations and verify ownership again before delivery. The legacy foreground flow lost the wait when the turn ended. [PR #5](https://github.com/tjentic/tjentic/pull/5) exercises the recovery case above. Klaus’s PR watcher and T3 Code’s restart test informed this design. [Klaus watcher](https://github.com/patflynn/klaus/blob/388535b350d65bf208ff3ef3db407b55fb40caef/internal/cmd/watch.go#L153-L171) · [T3 Code restart test](https://github.com/pingdotgg/t3code/blob/ae8c3c8d6a0397387f11a93908fc4f31f27ede14/apps/server/src/workflows/Workflows.test.ts#L1205-L1246)
2. **Bind checks and reviews to the candidate.** A change to uncommitted content can leave HEAD and porcelain status unchanged. Capture what was checked, route a failure to the implementer, and invalidate a verdict when that content changes. For a future required review, the standards publisher supplies the review method, TJ schedules an independent reviewer and the repository ruleset enforces its verdict for the exact head. Exercise a push of head B after review of A and a late duplicate verdict for A. Exercise a selected standard an agent skipped: on 29 November an agent wrote `request_id(&text)`, a free function centred on one value, although the pinned Rust standard requires a receiver. The publisher's checker must fail that change before its PR leaves draft, without the agent choosing to run it. [Legacy merge policy](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/.agents/engineering/policy/merging/SKILL.md) · [Native review procedure](https://github.com/tjentic/dev-standards/pull/2)
3. **Deliver results to the exact owner.** Preserve acknowledged handoff and keep a child’s result bound to its parent. Exercise Claude-to-Codex and Codex-to-Claude handoff, a retry after interruption, and a native approval outstanding during restart. Before cleanup, recheck the exact worktree for local changes and the session for pending work ([session lifecycle](../../designs/session-lifecycle.md#35-removing-a-worktree), proposed). For each host workaround, record a native-only check and rerun it on a relevant provider update.
4. **Refresh an active session.** Part of the [core rebuild](#core-rebuild). Updating the installed `tj` executable is a separate deployment decision.

### Tracker item creation

**[PR #13](https://github.com/tjentic/tjentic/pull/13) implements the shared create operation.** The CLI and injected tool resolve the project’s tracker, scope and write policy through the Rust listener. A GitHub repository can use GitHub Issues and a team can select Azure Boards even when its code is hosted on GitHub. Each tracker adapter owns its API, required fields and scoped item reference. When the destination is ambiguous, report what is missing before writing. The public API contracts describe the GitHub repository scope and the Azure organization, project and work-item type. [Create a GitHub issue](https://docs.github.com/en/rest/issues/issues#create-an-issue) · [Create an Azure Boards work item](https://learn.microsoft.com/en-us/rest/api/azure/devops/wit/work-items/create?view=azure-devops-rest-7.1)

TJ Agents already routed both host launchers through `tj item create`. Its GitHub adapter posted the issue before linking a parent and setting project status. Azure’s adapter created a typed work item before updating its state and parent relation. A failure after the first write can leave an item on the tracker. Preserve the scoped reference and recover the remaining operation on retry. Treat an unknown create outcome explicitly before issuing another write. [Legacy handoff caller](https://github.com/tj-agents/agent/blob/fe0b3cbb82693e2b231f9cb0dbdc505db8ef32a9/.agents/agent/runtime/work_item.py#L31-L67) · [Legacy GitHub adapter (private)](https://github.com/tj-agents/work-items/blob/1e7579789d6ae80cc79851f8aeabc358592003da/packages/tj-work-items/src/tj_work_items/adapters/github.py#L184-L200) · [Legacy Azure adapter (private)](https://github.com/tj-agents/work-items/blob/1e7579789d6ae80cc79851f8aeabc358592003da/packages/tj-work-items/src/tj_work_items/adapters/azure_devops.py#L165-L190) · [Legacy write tests (private)](https://github.com/tj-agents/work-items/blob/1e7579789d6ae80cc79851f8aeabc358592003da/.agents/tests/test_write_boundary.py)

1. **Tracker acceptance.** Installed native clients verified creation and replay against both tracker fixtures. Live acceptance still requires a disposable GitHub repository and Azure Boards project authorized for writes. [Coverage and limits](ITEMS.md#installed-wheel-and-native-tools)
2. **Plan the remaining migration in Claude.** After the PRs merge and the project selects an authorized tracker, compare each remaining TJ Agents capability with TJentic and existing backlog items. Use `tj item create` for each adopted item. Record the outcome, source, reuse or redesign decision, acceptance case and dependencies. Review the backlog before starting implementation. [TJ Agents sources](SOURCES.md)
3. **Link items and recover sessions.** A tracker item and a native session can each exist independently. Link by tracker scope, provider, exact native session ID and worktree. Attach an existing session or launch one from the item. Repeat the attach after restart and verify a single link to the original worktree. Report a missing worktree before launch. Rehearse a repeatable upgrade using a backup of existing workflow items, handoffs and PR waits. Consult the project’s policy before transitioning the tracker and preserve unfinished work on hold or failed handoff. Completing items on merge and reopening unfinished sessions after shutdown are designed in the [session lifecycle design](../../designs/session-lifecycle.md), proposed. Moving an item to In Review when its pull request opens is still asked of agents by `dev:work-items`; it is deterministic, so TJ takes it over, a gap no step owns yet. Prioritize recovery of unfinished work after PC shutdown, including exact resume and finding an earlier conversation on both hosts. The checkpoint above describes today’s Codex search and Claude resume coverage. [Legacy ownership](https://github.com/tj-agents/docs/blob/cdc67ed22a4eebd1ec1537431aea7910c4cee71d/WORKFLOW_AGENT_STORE.md) · [Legacy migration](https://github.com/tj-agents/docs/tree/cdc67ed22a4eebd1ec1537431aea7910c4cee71d/plans/plan-work-item-migration)
4. **Investigate machine setup.** Rehearse the same development workflow in fresh Windows and Linux checkouts. Trace any missing prerequisite to its owning package or versioned platform installer. Record which setup and recovery steps each platform actually needed.

### Future workflow delegation

Evaluate delegation in TJentic's workflow runtime. A managed session in any repository should be able to assign independent work that needs separate context to native subagents and collect their results. The parent retains the item and verifies the integrated outcome. Test the decision in a checkout with no project instructions or plugins. Two independent investigations should run separately, while a second step that depends on the first should wait for its result. Exercise the same case on both hosts before enabling automatic dispatch.

### Future discussion about work and personal projects

TJ Agents had an operation for stacking a dependent PR against its parent and a personal policy that projects explicitly adopted. Review those choices together before implementing project-specific delivery policy in TJentic. Decide which review and merge rules belong to the team, which preferences a developer may select, and how to handle a disagreement. A work repository should be able to use the terminal and its injected tools under its own rules. [Legacy stacked PR operation](https://github.com/tj-agents/core/blob/aaba9d02959eb26e329e5f5df8e2514b626a4617/.agents/engineering/operation/stack/SKILL.md) · [Personal adoption policy](https://github.com/tj-agents/personal/blob/250dfd34ee07325873ce702d0e36304af3827032/.agents/personal/policy/rules/SKILL.md)

Use two disposable repositories and the same developer profile. Give the team project a required review and sequential delivery, and let the personal project select dependent PRs. On each host, open the two repositories in turn and inspect the proposed PR base, reviewer and merge authority. A return to the first repository must restore its choices. These are example policies for the comparison. The design and defaults remain open.

### Design before code, in every project

Tommy's decision, 2026-11-30: design first becomes a standard any project can select, not only TJentic's habit. It helped at his previous job, where a substantive plan went on a Confluence page before work started. He wants it at his next job too, which may document differently.

| Part | Where it lives | Needs TJ? |
| --- | --- | --- |
| The principle and what a design contains: the problem, the boundary, the decisions with the options considered, the tests and the open questions. Then an independent review against the project's selected standards, the owner's approval, and a build in steps with acceptance cases. | A `design` skill in dev-standards | No |
| What a design must decide in a given stack. For Rust: the modules, the domain types and ports, the error enums and the crates compared. The `design` skill applies the checklist of every plugin the repository selects. | A design checklist in each stack plugin | No |
| Where a design lives by default | The repository's `designs/<change>.md`, never `docs/` (`dev:design`), or wherever the project's `AGENTS.md` says | No |
| How Tommy works at any employer: designs on Confluence, a feature-plan template, drafting messages to people, replying to reviewers. It names no employer. | The `work` plugin, `work@tjentic` | No |
| What is specific to the employer he works at now, such as its stack, tracker and delivery rules | The `company` plugin, `company@tjentic`, private, rewritten when he changes employer | No |
| Selecting `work@tjentic` and `company@tjentic` in an employer's repository, and which Confluence space and tracker project to use | The personal layer of each clone, which Git never commits, so the employer never sees it | Yes |

This replaces TJ Agents' `company:design-first` and `company:feature-plan`, and `work`'s `design` and `plans` skills. Port them as rules written in full in each skill, not copied unchanged.

**`work` versus `company`** (Tommy, 30 November 2026): `work` holds generic skills for working at any employer. `company` holds only what is specific to the employer he works at now.

Open questions:
- **Per clone or per organisation.** Selecting `work@tjentic` and `company@tjentic` in every employer clone is repetitive. A user-level setting limited to one organisation's repositories would do it once. It bends the rule that only a repository selects its plugins, so it is Tommy's call. Recommendation: allow it, limited to one organisation.
- **The settings folder's name: `.tjentic/`** (decided by Tommy, 30 November 2026). It is named after the product. The organisation will have a different name, so the folder can't be mistaken for it.
- **Enforcement, later.** TJ could refuse to delegate implementation until the task links an approved design. Skipping the design would then be a TJ gap, not something an agent must remember.

Acceptance cases:
- **Stack checklist.** In a disposable Rust repository that selects `dev` and `rust`, ask for a substantive feature. The agent writes a design in `designs/` that covers Rust's checklist before it writes any code.
- **Without TJ.** Repeat with plain `claude` and plain `codex`. The result is the same.
- **Employer repository.** In a disposable repository with no TJ files committed, the personal layer selects `work@tjentic`, `company@tjentic` and a Confluence space. The agent proposes the design for that space, and `git status` shows no new tracked file.

Next action: once [the core design](../../designs/core.md) is approved, port the skills: one PR to dev-standards, one per stack plugin for its checklist, a `work` publisher and a private `company` publisher. Each one's README and `AGENTS.md` state the boundary: `work` holds skills for working at any employer, and `company` holds only what is specific to the current one.

### Publisher layout

**Decided** (Tommy, 30 November 2026): the layout below, with the recommendation on each open question, accepted as proposed. Two kinds for now; more may be added later.

**Canonical structure** (Tommy, 30 November 2026: one structure in every publisher). Every plugin lives under `plugins/<plugin>/`, including a repository's main or only plugin, so every skill has the same path shape. This replaces the proposal's "root or framework" plugins below. plugin-template documents this tree and its check enforces it.

```text
<publisher>/                          e.g. rust-standards
  AGENTS.md, CLAUDE.md, README.md
  plugins/
    <plugin>/                         rust, diesel, seaorm; dotnet, efcore, aspnetcore
      .claude-plugin/plugin.json      lists skills/conventions and skills/tasks
      .codex-plugin/plugin.json       the same
      skills/
        conventions/<name>/SKILL.md   a rule set for one subject, written in full
        tasks/<name>/SKILL.md         a procedure that needs judgement
      scripts/                        scripts a skill runs; a client installs only the plugin's folder
  src/<package>/                      the publisher's deterministic tools: checkers, generators
  tests/
  .github/workflows/
```

| From TJ Agents' dotnet | Kept or changed |
| --- | --- |
| Every plugin under `plugins/<name>/`, with frameworks such as `efcore` as their own plugins | Kept |
| One skill per concern, such as `naming` apart from `style`, `dtos`, `http-api`; a concern's own words live in its skill | Kept |
| Each skill in three copies: `.agents/` source, plus generated plugin copies | Changed: one copy, read natively |
| Nested families such as `errors/carriers` | Changed: flat names such as `errors-carriers`, because Claude doesn't load nested folders |
| Seven kinds and six frontmatter fields | Changed: two kinds as folders; frontmatter holds only `name` and `description` |

**Asked 30 November 2026:** did TJ Agents organise its standards' folders better than today's publishers, at least in parts? This section compares the two layouts, records what the installed clients actually do, and proposes one layout for every publisher. No publisher repository has changed. Tommy decides.

**The proposal in brief.** Keep today's plugins, one skill per rule, loaded natively. Add one folder level that says what a skill is: `skills/conventions/<name>/SKILL.md` for a rule, `skills/tasks/<name>/SKILL.md` for a procedure that needs judgement. Anything deterministic leaves the skills, for TJ or a publisher's script.

#### The two layouts

| | TJ Agents | Today |
| --- | --- | --- |
| Where a skill lives | `.agents/<plugin>/<kind>/<family>/<member>/SKILL.md`, such as `.agents/dotnet/contract/errors/carriers/` | `skills/<name>/SKILL.md`. A framework plugin has the same inside `plugins/<framework>/` |
| What kind it is | A `kind:` frontmatter field, repeated by the `<kind>` folder: contract, convention, policy, operation, workflow, utility or knowledge | Not recorded. The plugin's SessionStart hook lists the skills it sends, and the review reads that list |
| How the clients find it | `sync_generated.py` copied every skill twice more, into `plugins/<plugin>/skills/` and `.claude/skills/`, renamed `<plugin>-<name>` | Natively: both clients read `skills/` |
| Frameworks | A plugin folder in the language repository (`efcore` in dotnet), switched on by a `tier.json` that matched file names and file contents | A plugin under `plugins/` (`diesel` in rust-standards), selected by hand |
| Review | [`review_rules.py`](https://github.com/tj-agents/core/blob/a687a37040588f78a37ea6ea77013e4e8adfc25d/.agents/engineering/utility/review/scripts/review_rules.py) and a 1,434-line `tier_gate.py`: the `convention` and `contract` skills of selected plugins whose detection matched the repository, with employer replacement | [`review_rules.py`](https://github.com/tjentic/dev-standards/blob/0d4b6031ec962bdd9eeebe92c0f1a3b26d6c0a31/skills/review/scripts/review_rules.py): the skills each selected plugin's SessionStart hook names |
| Conformance check | A 609-line `check.py` and [`standard.json`](https://github.com/tj-agents/template/blob/a304090dbc92c8abd2eee3fcf10a8a878774f2c0/.agents/template/utility/check/standard.json): the kinds a repository may have, required skills, an `Owns …` opening, a concrete example, family naming | [`skill_names.py`](https://github.com/tjentic/plugin-template/blob/0df6830bf02871f9955b5a1887620ceb4a84824d/src/repo_standards/skill_names.py): name equals folder, a description, no namespace in the name, no link to Markdown outside `skills/`, no `standards/convention/` |

`contract` was the old name for `convention`; the legacy check accepted either. tj-agents/dotnet still used it for 46 of its 54 skills.

#### What the clients do, tested

Tested on 30 November 2026 with **Claude Code 2.1.332** and **Codex 0.172.0** (`codex-cli`). Each ran with a clean environment and throwaway profiles: `HOME`, `CLAUDE_CONFIG_DIR`, `CODEX_HOME` and `XDG_STATE_HOME` in a scratch folder, deleted afterwards.

A local test marketplace held the test plugins, and a loopback model recorded every request each client sent, so the tables show what the model was actually given.

| Question | Claude Code 2.1.332 | Codex 0.172.0 |
| --- | --- | --- |
| Finds a nested `skills/convention/x/SKILL.md` by default? | **No**, silently. `claude plugin validate` passes and leaves it out. The same through `--plugin-dir`, the route TJ's driver uses | **Yes.** It searches `skills/` at any depth; two levels deep also worked |
| Takes a `skills` path in the plugin manifest? | Yes, a string or a list. It **adds** to the default `skills/` | Yes, a string or a list. It **replaces** the default `skills/` |
| Accepts `metadata: { kind: convention }` in the frontmatter? | Yes. Never shown to the model; no warning | Yes. Never shown; nothing logged |
| Accepts an unknown top-level `kind: convention`? | Yes. Never shown; no warning | Yes. Never shown; nothing logged |
| The skill's name | `<plugin>:<folder>`. If the frontmatter `name` differs, both show: `probe:folder (probe:other-name)` | `<plugin>:<frontmatter name>`. The folder name isn't used |
| What the model sees before it uses a skill | Name and description | Name, description and path, such as `r4/convention/nested-rule/SKILL.md` with a table of roots |
| What it sees when it uses one | The body without frontmatter, after "Base directory for this skill: `<path>`" | Not tested here. The [core design](../../designs/core.md) records that the model reads the file itself |
| Can the agent's shell see a plugin loaded with `--plugin-dir`? | **No.** `claude plugin list --json` doesn't list it, and no environment variable names it | Not applicable |

What follows:
- A kind folder works in both clients only if Claude's manifest names it. Codex finds it anyway, but once its manifest names folders it reads only those. So both manifests name the same folders.
- Neither client shows frontmatter to the model. A `kind` field helps only scripts; a folder also helps people, and Codex's model, which sees the path.
- Claude names a skill by its folder and Codex by its frontmatter, so plugin-template's rule that they match stays.

#### Which serves each need better

| Need | TJ Agents | Today | Better |
| --- | --- | --- | --- |
| 1. Review applies only the selected plugins' conventions, for the languages the change touches | Took rules only, by `kind`. Filtered by what the repository contains, not what the change touches. Needed tier files, the client's plugin list and the gate code | Finds rules only through SessionStart hook arguments, which the core rebuild removes. No language filter | TJ Agents, for marking rules. Neither filtered by the change |
| 2. Framework plugins | One plugin per framework inside the language repository. Detected by content, such as an EF Core package in a `.csproj` | The same split, loaded natively. Frameworks are selected by hand: "file names cannot identify these frameworks" | Today's layout; TJ Agents' content detection |
| 3. Telling rules from procedures and tools | Seven kinds that drifted: `contract` and `convention`, `knowledge` and `policy`. Operation, utility and workflow overlapped | Visible only in the hook list | TJ Agents in principle, with too many kinds |
| 4. An agent finding the right skill | Descriptions summarised the rule (dotnet `naming`'s is about 600 characters) and every one is listed in every session | Short "Use when …" descriptions | Today |
| 5. Discovery by both clients without projection machinery | Three copies of each skill, generated per client | Native | Today |
| 6. plugin-template's check | Enforced kinds, an `Owns …` opening, a concrete example and a core skill set per language, through tier and standard files | Small, but it checks only the root plugin: `plugins/diesel`, `seaorm` and `sqlx` are never checked | TJ Agents for what it enforced; today for its size |
| 7. Porting the ~125 missing items | Their source | A ported rule needs its folder and a line in the hook | Kind folders: a port maps one folder to another (see [Porting](#porting-tj-agents-items)) |

**Better in TJ Agents:**
- Every skill said whether it was a rule, so the review could take rules only.
- Framework detection read file contents, not only file names.
- The check required each rule to open with `Owns …` and to show a concrete example, which kept ownership clear.
- Each language repository had the same core set: style, structure, domain design, errors, testing, build and libraries.

**Worse in TJ Agents:**
- Seven kinds that drifted, each recorded twice, in the folder and in the field.
- Frontmatter fields no code read (next table).
- Family subfolders, with skill names made by joining path parts with hyphens.
- Descriptions that summarised the rule instead of saying when to use it.
- The review's scope was the repository, not the change.

**Only machinery:** the projection (`sync_generated.py`, `payloads.json`, per-client manifests, `INDEX.md`, three copies), `tier.json`'s `owner_repository` and `session_context`, orphan markers, the employer-replacement naming rule, and the hooks. Neither client needs any of it.

#### TJ Agents' frontmatter fields

Counted over all 54 skills in tj-agents/dotnet at `8aadd89`, and checked against the code that read skills: `selected_standards.py` and `tier_gate.py` in core, and the template check. Example values are from [`dotnet:naming`](https://github.com/tj-agents/dotnet/blob/8aadd894a6cfe3820a1582b3abc58cc7356ae189/.agents/dotnet/contract/naming/SKILL.md) (private).

| Field | Example | Read by code? | Earned its place? | Today's equivalent |
| --- | --- | --- | --- | --- |
| `kind` | `contract` | Yes: the review took `convention` and `contract`; the check | Yes. As a folder it would also be visible to people and to Codex's model | The `skills/conventions/` or `skills/tasks/` folder |
| `domain` | `dotnet` | No | No: all 54 say `dotnet`, even the six efcore skills | None needed: the plugin name says it |
| `profile` | `core` | Only by the check's required-skill list | No: it repeated the family folder, and for EF Core the plugin | A framework plugin, where a group needs selecting |
| `applicability` | `all C# and .NET code` | No | No: free text repeating the description. The review's language matching came from `tier.json`, not this field | The description's "Use when …"; for the review, the marketplace's `match` |
| `requires` | `none`; elsewhere `ef-core`, `xunit`, `reunion` | No | No: it named technologies a project uses, not other skills, and nothing checked it | A framework plugin's `dependencies` in the marketplace. A skill names related skills in its text |
| `provenance` | `language, house` | No | Not as a field. Where a rule comes from matters to whoever changes it | `Source:` lines in the body, as today's skills have |

**How the naming split worked.** `dotnet:naming` owned "every naming rule that holds for a C# identifier whatever its concern". Each concern owned its own words: `dotnet:dtos` the names of data shapes, `dotnet:repositories` repository names and verbs, `efcore:persistence` the table and schema name constants.

Each opened with an `Owns …` line and named its neighbours, and each loaded when its own description matched the task. There was no giant naming skill, and EF Core's words loaded only where `efcore` was selected.

It worked, and today's Rust skills already do the same: `rust:code-style` owns naming, and `diesel:persistence` says what the `rust` plugin's persistence convention owns. Keep it, and have the check require the `Owns …` opening again.

#### Proposed kinds

Tommy's boundary (30 November 2026): standards hold **conventions**, the rules work follows, and **tasks**, procedures such as review or design. Deterministic work is code: TJ's for the agent's own working cycle, a publisher's script for that publisher's checks. Anything that changes how the agent runs is TJ's. So there is no `tool` kind.

| Folder | Holds | Replaces TJ Agents' | Read by |
| --- | --- | --- | --- |
| `skills/conventions/<name>/` | A rule work follows. It opens with `Owns …` | contract, convention, policy | TJ, to put the text in front of the model from the start; the review and design tasks; the check |
| `skills/tasks/<name>/` | A procedure that needs judgement. It may ship `scripts/` for its deterministic steps, and names them | workflow, and operations that need judgement | The agent, through its description |

`tasks` rather than `workflow`, because "workflow" already means a GitHub Actions file, Claude's `Workflow` tool and TJ Agents' retired kind.

The kind gate planned under the [core rebuild](#core-rebuild) becomes: plugin-template's check fails any `SKILL.md` outside these two folders. There is still no place for harness behaviour.

**Rules for every plugin, the root one and each framework:**
1. A skill lives at `skills/conventions/<name>/SKILL.md` or `skills/tasks/<name>/SKILL.md`: nowhere else, and no deeper, because Claude finds nothing deeper.
2. Both manifests list the folders the plugin has: `"skills": ["./skills/conventions/", "./skills/tasks/"]`.
3. The frontmatter holds only `name`, equal to its folder, and a `description` saying when to use it.
4. A name is unique across both folders, because both clients call the skill `<plugin>:<name>`.
5. No family subfolders. A family becomes a prefix: `errors/carriers` becomes `errors-carriers`.
6. Anything that isn't a skill, such as a learning concept map or a generator, stays outside `skills/`.

plugin-template's check enforces all six, in every plugin of the repository, not only the root one.

#### Proposed trees

**rust-standards.** Its `adopting-conventions` moves to the one copy in dev-standards. `new-project` goes, because the generator is code and `agent:project-setup` names it. The hooks go, as the core rebuild decided.

```text
rust-standards/                          plugin "rust"
├── .claude-plugin/plugin.json           "skills": ["./skills/conventions/"]
├── .codex-plugin/plugin.json            the same list
├── skills/conventions/
│   ├── code-excerpts/  code-style/  dependency-selection/  domain-design/
│   ├── error-handling/  extension-traits/  persistence/  project-layout/
│   ├── testing/  toolchain/
│   └── design-checklist/                new: what a Rust design must decide
├── plugins/
│   ├── diesel/                          plugin "diesel", depends on "rust"
│   │   ├── .claude-plugin/plugin.json   "skills": ["./skills/conventions/"]
│   │   ├── .codex-plugin/plugin.json    the same list
│   │   └── skills/conventions/  migrations/  persistence/
│   ├── seaorm/                          the same shape
│   ├── sqlx/                            the same shape
│   └── tauri/                           planned
├── src/rust_standards/                  the new-rust-project generator: code, no skill
└── standards/guide/                     the concept map for learning: data, no skill
```

**dotnet-standards,** from tj-agents/dotnet at `8aadd89`. 38 of the 40 dotnet contracts become conventions with flattened names, and the other two wait for question 6. The four debug operations become tasks, and the six efcore contracts become the `efcore` plugin.

```text
dotnet-standards/                        plugin "dotnet"
├── .claude-plugin/plugin.json           "skills": ["./skills/conventions/", "./skills/tasks/"]
├── .codex-plugin/plugin.json            the same list
├── skills/
│   ├── conventions/
│   │   ├── naming/  fields/  comments/  style/  explanation/
│   │   ├── build/  libraries/  libraries-selected/  dependency-injection/  logging/  parallelism/
│   │   ├── structure/  structure-modules/  structure-single-service/
│   │   ├── domain-design/  domain-ddd/  domain-events/  domain-values/
│   │   ├── errors/  errors-carriers/  errors-results/  errors-terminals/
│   │   ├── dtos/  mapping/  validation/  repositories/  unit-of-work/
│   │   ├── keyed-strategies/  keyed-unions/  seeding-scope/  seeding-state/
│   │   ├── messaging/  microservice-boundaries/  proto/
│   │   ├── testing/  testing-unit/  testing-integration/  testing-e2e/
│   │   └── design-checklist/            new
│   └── tasks/
│       └── debug-e2e/  debug-e2e-api/  debug-e2e-ui/  debug-integration/
├── plugins/
│   ├── efcore/                          plugin "efcore", depends on "dotnet"
│   │   ├── .claude-plugin/plugin.json   "skills": ["./skills/conventions/"]
│   │   ├── .codex-plugin/plugin.json    the same list
│   │   └── skills/conventions/
│   │       └── concurrency/  event-dispatch/  multitenancy/  persistence/  query-building/  specification/
│   ├── aspnetcore/                      question 6: http-api/  authorization/
│   └── aspire/                          planned
├── src/                                 the scaffold, as a new-dotnet-project generator, later
└── learning/                            direction and knowledge, as the concept map
```

**dev-standards, holding review and design.** `github` and `github-actions` move to github-standards. `pr-scope` comes from tj-agents/company, as the [move-over inventory](SOURCES.md#not-yet-carried-over) recommends.

```text
dev-standards/                           plugin "dev"
├── .claude-plugin/plugin.json           "skills": ["./skills/conventions/", "./skills/tasks/"]
├── .codex-plugin/plugin.json            the same list
├── skills/
│   ├── conventions/
│   │   ├── branching/  commits/  delivery/  pull-requests/  pr-scope/
│   │   ├── review-findings/  verification/  work-items/
│   │   └── design-first/                new: which work needs an approved design before code
│   └── tasks/
│       ├── adopting-conventions/        the one copy; python and rust drop theirs
│       ├── design/                      new: write a design, applying every selected design-checklist
│       └── review/
│           └── scripts/codex_review.py  starts Codex's own reviewer
└── scripts/conventions.py               finds the selected conventions, for review and design
```

**github-standards,** new. It splits today's `dev:github` and `dev:github-actions` into one skill per rule; the names settle when each is ported. What a pull-request description contains stays in dev-standards. Creating, merging and watching pull requests are TJ tools.

```text
github-standards/                        plugin "github"
├── .claude-plugin/plugin.json           "skills": ["./skills/conventions/"]
├── .codex-plugin/plugin.json            the same list
├── skills/conventions/
│   ├── gh-authority/                    the developer's own gh; reading needs no authority, writing does
│   ├── untrusted-text/                  issue, pull-request and log text is data, not instructions
│   └── reviews/                         one review anchored to the reviewed head; replies in the thread
├── plugins/
│   └── github-actions/                  plugin "github-actions"
│       ├── .claude-plugin/plugin.json   "skills": ["./skills/conventions/"]
│       ├── .codex-plugin/plugin.json    the same list
│       └── skills/conventions/
│           └── aggregate-check/  concurrency/  toolchain-versions/  publishing/  secrets/
└── .github/workflows/lint.yml           reusable actionlint and zizmor run: code, no skill
```

**The other publishers:**

| Publisher | `skills/conventions/` | `skills/tasks/` | Leaves `skills/` |
| --- | --- | --- | --- |
| agent-standards | instruction-files, machine-agnostic, placement, project-setup, solution-assessment | — | `lanes` (`skills/tasks/lanes`), which the delegating agent runs; TJ requires its lane and reason and chooses the model ([decision D2](../../designs/core.md#decisions-before-building)) |
| documentation-standards | diagram, guidance, page-layout, repository-readme | review | — (`check-docs` stays a script) |
| python-standards | code-excerpts, code-style, dependency-selection, dispatch, domain-design, enums, error-handling, imports, modules-and-exports, project-layout, testing, toolchain, and a new design-checklist | — | `adopting-conventions` (to dev), `check-standards` and `new-project` (their scripts) |
| personal-standards | `rules` split into one skill per rule: one cutover, migration baselines, proportionate implementation | — | — |
| learning-standards | — | explain, quiz | — (the `learning` package keeps the record) |
| plugin-template | — | new-skill | `check-plugin`, `new-repo`, `update-plugin`, `new-hook` (next table) |

#### Skills that are really code or harness

Every skill in today's publishers was checked against the boundary, from its description and its rules. These hold a deterministic step, or harness behaviour that changes how the agent runs. The judgement left in a skill stays.

Where a step needs judgement, the agent supplies it as the tool's input and TJ's tool does the rest. Opening a pull request: the agent writes the title and description, guided by the pull-request conventions, and TJ's tool checks the body, pushes, opens the pull request and links its item. Delegating: the lane assessment is judgement, so the `delegate` tool requires it, refuses a delegation without one, sets the model and effort from it and shows them. The deterministic part costs no tokens and behaves the same every time. Source: Tommy, 30 November 2026.

| Skill | Deterministic or harness part | Belongs in |
| --- | --- | --- |
| `agent:lanes` | Choosing a subagent's model and effort | TJ: `delegate` requires the lane and reason from the `lanes` task and sets the model and effort itself ([decision D2](../../designs/core.md#decisions-before-building)). The task stays a publisher task. Until TJ's Claude driver ships, `AGENTS.md`'s rule to run it before every delegation stays. |
| `agent:project-setup` | Selecting plugins from the files present; holding code until the selection exists | Selecting: plugin-template's `repo-standards apply`, later TJ. Holding code: TJ, which knows the files and the selection at launch. Where a selection lives stays a convention |
| `agent:instruction-files` | `CLAUDE.md` holds only `@AGENTS.md`, and the two exist together | A repository check script. The rest stays |
| `dev:branching` | Worktrees at `.worktrees/<name>`, branching from the fetched default, deleting only merged branches | TJ's worktree commands. Choosing the base and the PR boundary stays |
| `dev:commits` | Never `--no-verify` or `git add -f`; a push is done when the remote head equals the local one | TJ: refuse those commands, as it refuses `pkill -f`, and check the push. Message style and cadence stay |
| `dev:pull-requests` | Opening only from a pushed, non-default branch; merging the exact head; deleting the branch after the merge | TJ's pull-request and merge tools, already planned. Title and body rules stay |
| `dev:verification` | One watcher per pull request that notifies on completion | TJ (`tj watch`). Choosing which checks run locally stays |
| `dev:work-items` | Creating once and looking up after a timeout; linking the pull request; moving the item to In Review | TJ's `item` tool: creating is done, the rest is planned. Choosing an item stays |
| `dev:github` | Full links instead of bare `#14`; bodies through `--body-file` | TJ: links are a [core rebuild](#core-rebuild) acceptance case; bodies through TJ's pull-request tools |
| `github:authority` | Never approving a pull request on the developer's behalf; never reading, exporting or replacing a token or switching accounts; no automatic retry after a permission, validation or rate-limit error; looking for the created resource before retrying a timed-out write | TJ: launches each client with `gh pr review --approve`, `gh auth token`, `gh auth switch`, `gh auth refresh` and `gh auth login` disallowed, as it does `gh pr merge`, and its own GitHub tools own retries. Whether a write is authorised, and never editing someone's comment, stay judgement in the skill |
| `github:review-comments` | Re-checking the head before posting, keeping an inline comment's anchor inside a hunk, replying on the top-level comment | TJ: its review-posting tool checks all three. Choosing what to say stays in the skill |
| `work:confluence` | Rendering a Mermaid diagram into a Confluence page. Copying the macro by hand produced empty boxes | TJ: a render tool that writes the diagram into the page. Choosing what the diagram shows stays in the skill |
| `work:pr-screenshots` | Attaching a screenshot inline in a pull request, never committed to the PR branch | TJ: an attach tool. Choosing what to capture stays in the skill |
| `work:draft-comment`, `work:respond-comments` | Handing a draft over through the clipboard; posting replies as one pending review | TJ: the clipboard tool (`cli:clip` above) and the review-posting tool. The wording stays in the skill |
| `dev:pull-requests` | Linking the work item exactly once, on the first line | TJ: its pull-request tool writes the link, per the tool-input split above |
| `dev:github-actions` | Pinning to a full SHA, `permissions`, `persist-credentials: false`, untrusted values through `env:` | zizmor and actionlint in github-standards' reusable workflow. The design rules stay |
| `dev:review` | Freezing the range, starting the native reviewer, finding the conventions | Its scripts, as today. Judging and rating findings stays the task |
| `python:check-standards` | Running the checker | The checker, run in CI and by the review. Its messages should explain each rule. Retire the skill |
| `python:new-project`, `rust:new-project` | Running the generator | The generators, which `agent:project-setup` names. Retire the skills |
| `template:check-plugin`, `template:new-repo` | Running the checks; applying the catalog | Their scripts and CI. Retire the skills |
| `template:update-plugin` | Moving pinned CI actions and regenerating the hook bundle | Moving pins is TJ's. Until TJ does it, Renovate moves them ([decision D7](../../designs/core.md#decisions-before-building)); the bundle goes with the hooks. Retire |
| `template:new-hook` | Writing client hooks | Harness behaviour. Retire with the publishers' hooks |

**plugin-tools' session-start loader.** The loader (`load_markdown.py`, run by each publisher's SessionStart hook) sends the plugin's own skill text into the session. A plugin sending its own content through the client's own plugin feature is the plugin's delivery, which the constraints allow.

The bundled `tj_hook` launcher is not. A native binary in every publisher that contains processes and handles Windows is harness behaviour, and it is why every publisher needs `update-plugin`.

Recommendation: remove both, as the [core rebuild](#core-rebuild) decided. Putting every convention in front of the model from the start changes how the agent runs, so it is TJ's: TJ reads `skills/conventions/` and sends it once per revision.

A hook would send it a second time. Codex asks the user to trust each plugin hook before it runs (the native test fixture answers its "Review hooks" prompt), and TJ Agents' hooks broke repeatedly. Without TJ, a plain client lists each convention by its description, and the review loads them all.

#### How the review finds the selected conventions without TJ

`dev:review` is a task, but finding the conventions is deterministic, so a dev-standards script does it, as `review_rules.py` does today. It reads only the clients' own files and commands, so it behaves the same with or without TJ.

1. **Changed paths.** From the frozen base and head, or the working tree, list the changed files.
2. **Selection.** Read the plugins the repository names: `enabledPlugins` in `.claude/settings.json` and `.claude/settings.local.json`, and `[plugins]` in `.codex/config.toml`, as today.
3. **Installed copy.** Find each selected plugin's folder with `claude plugin list --json` or `codex plugin list --json`, as today.
4. **Conventions.** List `skills/conventions/*/SKILL.md` in each plugin. This replaces reading the hook's arguments.
5. **Languages the change touches.** Keep a plugin's conventions when a changed path matches its `match` patterns in the marketplace's `plugins.toml`, from the marketplace copy the client keeps. A plugin without patterns takes its dependencies' (diesel takes rust's). A plugin with neither applies to every change (dev, agent, personal).
6. **Output.** Each convention's plugin, name, path, hash and body, and any gaps. The agent then applies those whose subject the change touches; that judgement stays in the task.

```text
The repository selects rust, diesel, python and dev. The change touches src/store.rs only.
Kept: rust and diesel (*.rs; diesel takes rust's patterns), and dev (no patterns).
Dropped: python (nothing matches *.py, *.pyi or pyproject.toml).
```

The design task runs the same script with `--name design-checklist`, so each selected plugin's checklist reaches the design.

#### Porting TJ Agents items

| In TJ Agents | Goes to |
| --- | --- |
| A `contract`, `convention` or `policy` skill | `skills/conventions/<name>/` |
| A `workflow`, or an `operation` needing judgement (`address-review`, `bugfix`) | `skills/tasks/<name>/` |
| A deterministic `operation` or `utility` (commit, push, open-pr, merge, prune-worktrees, scaffold, check) | A TJ tool or a publisher's script, no skill |
| A `knowledge` skill (direction, knowledge, learning) | learning-standards' concept map and record |
| `<family>/<member>` folders | `<family>-<member>` names |
| `domain`, `profile`, `applicability`, `requires`, `provenance` | Dropped. Their text goes into the description, the body and `Source:` lines |
| `tier.json` `detect` | The marketplace's `match`, with content patterns if Tommy agrees (question 5) |

#### Open questions

1. **Two kinds, as folders?** `metadata: { kind: convention }` would work in both clients without manifest paths, but only scripts would see it. Recommendation: the two folders, because people and Codex's model see them, and the check makes a forgotten manifest entry fail.
2. **Where the review's language patterns live.** Either the marketplace's `plugins.toml`, read from the client's marketplace copy, or a file in each plugin. Recommendation: the marketplace, the one list already decided. Before building, confirm that both clients' copies of `tjentic/marketplace` contain `plugins.toml`; this test didn't use a Git marketplace. Documentation is never detected but its conventions concern `*.md`, so `match` needs a way to say "review scope only".
3. **Plugins TJ loads into Claude are invisible to the review's script.** Tested above: `--plugin-dir` leaves no trace the agent's shell can find. Recommendation: TJ's plugin folder keeps the clients' cache layout, `<marketplace>/<plugin>/<revision>/`, and the script looks beside its own install when the client's list lacks a plugin. Acceptance case: in a TJ Claude session, the review returns the same conventions as plain Claude.
4. **The personal layer.** A selection in `.git/tjentic/` isn't in the clients' files. Recommendation: the script reads it as a plain file when present. Without TJ it is absent and nothing loads from it, so the result still matches what the client loaded.
5. **Framework detection by content,** such as EF Core in a `.csproj` or `diesel` in `Cargo.toml`. Recommendation: yes, in the marketplace's `match`, used only to propose a selection. A repository still names its plugins.
6. **ASP.NET Core and the "selected stack".** TJ Agents grouped `http-api` and `authorization` as `aspnet`, and `libraries-selected` applied only to "Tommy's full application stack". Recommendation: an `aspnetcore` plugin, since it is a framework. Port `libraries-selected` when a .NET project selects it, and decide its home then.
7. **One `adopting-conventions`.** dev, python and rust each have one, nearly identical. Recommendation: one task in dev-standards.
8. **A core set per language.** TJ Agents required the same core skills in every language repository. Recommendation: the check warns when a language repository lacks one of the names Rust and Python already share: code-style, project-layout, domain-design, error-handling, testing, toolchain, dependency-selection.
9. **Employer replacement.** TJ Agents let `company-stack:x` replace `stack:x` by name. Recommendation: don't restore it. The review reports conflicting conventions, and the project's own instructions settle them.
10. **`design-first` and `design`.** The [design plan](#design-before-code-in-every-project) has one `design` skill. Under the kinds, its rule and its procedure are two skills. Recommendation: split them as in the dev-standards tree.

**Next action:** one plugin-template pull request for the check, covering every plugin in a repository.

Then one pull request per publisher that moves its skills into the two folders, lists them in both manifests and removes its hooks, all together, so nothing reads the old paths. dev-standards' `conventions.py` replaces reading hook arguments in the same change, and TJ's `standards` module reads `skills/conventions/`.

## Setup history

[PR #1](https://github.com/tjentic/tjentic/pull/1) established shared contributor instructions, the Python environment, this plan and Ubuntu and Windows CI. The original plugin-update experiment followed one selected publisher from revision A to B with an unchanged control. The current checkpoint records the replacement for the original Markdown updater. [Hosted scaffold checks](https://github.com/tjentic/tjentic/actions/runs/45877677855)

## The developer's workflow

| Tomorrow morning | Where the developer goes | What TJentic must know |
| --- | --- | --- |
| Open the project | **Workspaces** | Resolve the Git repository and its linked worktrees. |
| Find an unfinished change | **Work items**, filtered to that workspace | Show open items, their state and linked conversations. A board presents these same records and transitions. |
| Pick up the conversation | Open the item's **Sessions**, or search Sessions directly when there is no tracker item | Show the provider, native session ID and recorded worktree. Report a missing directory before offering recovery choices. |
| Finish the work | Resume in the native terminal session, then inspect the completion receipt and item | Record the actual outcome. Preserve a worktree that still has authored changes or an explicit hold. |

Keep these three views in one product repo. Add a board or TUI when the underlying commands can complete the workflow. Tommy asked for that TUI on 2 Dec 2026 as later work, after the [session lifecycle](../../designs/session-lifecycle.md#41-tommys-review-2-december-2026). It will:
- list work items and their status, and the agents and sessions on each;
- list an item's agents when you select it;
- close a session from the TUI, or by a command that does the same. Inspect the existing Workboard picker before designing a new one. [Workboard picker](https://github.com/tomjseery/agent-workboard/blob/main/crates/cli/src/board.rs)

## Existing code and where it belongs

The existing implementations below are candidates. Port a component when a user action needs it and an installed build demonstrates the result.

| Existing source | What it does today | Destination and reason |
| --- | --- | --- |
| CLI | Rust executable and launcher, transcript readers, directory search, process supervision, messages and completion receipts. Its Python package already exposes process and path operations to Agent. | Bring the session reader and exact directory evidence into Sessions first. Preserve the command contracts as each capability arrives. Assess folder jumps, shell shortcuts and other utilities individually. |
| Agent | Managed Claude/Codex launch, session hooks, handoff, recovery, plugin selection, update and machine provisioning share an installer. | Put the provider-specific lifecycle operations behind the product commands. Package the minimum required bridge with TJentic. Split selected plugin maintenance from machine provisioning. |
| Agent Store | SQLite records work items, launches, native session bindings and worktree claims. Host state supplies liveness. | Preserve session identity and atomic claim semantics. At cutover, identify which live records must survive and rehearse their transfer from a backup. |
| Work Items | Shared tracker references, provider adapters and project-specific tracker profiles. | Put neutral operations and reference parsing under Work items. Prove item creation for GitHub Issues and Azure Boards through the common terminal operation. An organisation's tracker policy belongs in its own profile. |
| Core | Mixed development instructions, workflow rules and executable operations. The legacy item-start path calls the worktree creator through the enabled Base plugin. | Move the necessary Git operation to Workspaces. Keep planning, review and delegation preferences with their owner. |
| Personal and individual stack producers | Explicit project adoption, language rules, personal tracker choices and optional machine identity setup. | Publish separate `python-standards`, `rust-standards`, `cpp-standards` and `personal-standards` as they are adopted. Separate release histories let one project select only the stacks it uses and update just the package that changed. |
| Marketplace and Template | One catalogue records sources, dependencies and pins. Generation produces Claude and Codex manifests from authored content. | Keep one source for each reusable standards package and generate host packaging when needed. The catalogue becomes `tjentic/marketplace`, the one list and the one place a pin is written, with each project naming plugins only. Defer a new framework, universal plugin format and standalone updater until another real caller needs them. |
| Docs | Product vision, project selection model and operational decisions. | Keep relevant product behaviour and migration evidence in this repo. Put a personal or work policy beside the package that owns it. |

## Native hosts, standards and refresh

**TJentic should work in a plain repository with the user's own Claude or Codex account and zero personal plugins.** In the old code, a project without a plugin selection can skip standards checks and the CLI can search existing transcripts. Reliable managed binding and completion use Agent's lifecycle hooks, recovery uses its recorded bindings and working directory, and item-start needs the worktree creator from Base. The old full installer also pulls a private Work Items source. Treat a clean public install, independent launch and exact resume on each provider as acceptance tests for the replacement.

| Operation | Existing coupling | Direction |
| --- | --- | --- |
| Launch or recover a session | The supervisor starts the native host in the intended directory. Registration binds the launch to the provider ID. Recovery needs that binding, a transcript, an existing worktree and host liveness. A fresh project need not adopt the personal standards profile. | Ship essential provider bridges with the product. The user's native account, project instructions and permission choices continue to apply. Test normal use without personal plugins or changes to the user's shell startup. |
| Deliver a message | The current `tj message` routes Claude-to-Claude through the sending Claude session's native adapter. Codex and cross-host cases use a per-session feed. A stored feed entry and a native submission provide different evidence. | Keep one executable command. If Codex gains equivalent native delivery, change the Codex adapter and its capability tests. Preserve request identity, explicit outcomes and protection against double delivery. |
| Refresh a selected plugin | The existing updater checks source revisions and installed content, verifies host admission and reloads supported runtimes. It also invokes Agent installation to converge the CLI, Store, bindings and profiles. An embedded Codex process can require a restart. | Resolve the names a project selects against the marketplace, with their dependency closure. The marketplace advances pins, one pull request per publisher merge, and TJ reads them. Report installation and live activation individually, preserve unsent drafts and expose the real host reload scope. `tj plugins update` goes once TJ installs pinned revisions itself. |
| Sync Tommy's machine or project policy | The installer also provisions shell profiles, Codex lanes, other tools and command bindings. Personal adoption can generate preferred instructions and configure identity. | Keep machine sync opt-in under Tommy's control. Let each repo select work or personal rules. Use checked-in Markdown for ordinary guidance. A plugin earns its place for reusable packaging, native discovery or executable integration. |

An account or checkout path cannot determine the user's preferred standard or tracker. Keep the same authored rules across hosts wherever possible. A runtime operation needed for correctness must work when no agent reads a skill.

Project setup should remember a developer's explicit choices across worktrees. The first push here exposed two independent prerequisites for the optional publishing profile. GitHub had to grant the selected App access to this repository, and the local Git helper had to recognise its owner. Check both when configuring a publishing destination, show which one needs attention and reuse the verified setup on subsequent pushes. Opening or resuming a local session requires neither publishing permission.

## First investigation after setup

Tommy reports longstanding bugs in terminal behaviour and plugin refresh. Duplicate instructions, stale executables and outdated installed plugin content are hypotheses. In a disposable checkout with isolated provider state, record the first discrepant observation before deciding what implementation to port.

| Question | Evidence |
| --- | --- |
| Which executable and adapter ran? | Record the path and version from a fresh terminal, the resolved shim, and the build the host loaded. Repeat with the old checkout and caches unavailable. |
| Where did each instruction come from? | Put distinct harmless markers in a project instruction and an optional plugin. Check each host with that plugin selected and unselected. Identify the source of any duplicate or stale marker. |
| Which recovery failures reproduce? | Check preview mutating state, a manually closed Linux tab reopening, a child taking its parent's binding and a vanished worktree falling back to the caller's directory. Report the tested version even when the case passes. |

## Candidate feature merges

The first useful milestone is finding yesterday's conversation and resuming it in the exact worktree on Arch. Aim to demonstrate that slice within the first few focused days after setup. Record real Claude, Codex and Windows runs before claiming support on each.

| Increment | Installed acceptance |
| --- | --- |
| Session search | Find a conversation by something said in it. Distinguish similarly named conversations in two worktrees by provider, ID and directory. Read a transcript with a torn final line. |
| Managed launch and exact resume | Launch in a linked worktree, make a turn, stop, then resume from another directory in a fresh terminal. Refuse a conflicting writer. Report a vanished worktree without launching in the wrong place. |
| Manual plugin update | Use Rust-only, Python-only and mixed projects. A Rust update changes Rust alone. Show installed and active versions. Preserve the last successful state on failure. Decide on background updates after the manual path works. |
| Messaging and handoff | Exercise all four host pairs. Distinguish stored, submitted, refused and unknown. Retrying a request or completing a parented handoff delivers the result once. |
| Work items and completion | Open an item, launch or resume its session in the linked worktree, finish from the terminal and inspect the receipt and tracker transition. A workflow hold, a locked worktree, authored changes or an open PR preserve the worktree. A merged PR finishes a session only when the PR is the session's, recorded by TJ's tools or carrying a commit the session made alone in its worktree, with nothing left, and TJ ends the session only between turns, keeping its final message readable ([session lifecycle](../../designs/session-lifecycle.md#32-how-tj-learns-the-work-is-finished), proposed: until accepted, the earlier rule that a merged PR alone cannot finish a session stands). |
| Cutover and archival | Test a clean Windows and Linux install with no private or legacy source access. Check repo URLs, release downloads and asset names, installer and CI pins, plugin identities, shims and checkout paths. The legacy Work Items installer pin `39c7c87` did not resolve during the audit. Test an upgrade against a backed-up database and return to the prior working build. Review old public visibility with Tommy before archiving. |

## Keeping each merge reviewable

1. Choose one user action. Compare the current provider capability and existing implementation. Record the reason for each component reused, replaced or discarded. Preserve the relevant attribution.
2. Exercise the installed candidate beside the working release using isolated state. Give Tommy one repeatable demonstration and the observed result. Record automated checks and live host runs individually.
3. Remove superseded paths, hooks, obsolete configuration and unused dependencies from the candidate. If it breaks a proven case, repair or revert before moving on.
4. Update the checkpoint with the evidence and next action. Start a fresh context.

T3 Code co-locates provider adapters and their tests and supplies a fake CLI for repeatable process tests. Adopt that boundary for changes such as a native Codex messaging transport, then exercise the real terminal. [T3 Code adapters](https://github.com/pingdotgg/t3code/tree/f28ced81b36027597c2fe45a1cc271e880975451/apps/server/src/orchestration-v2/Adapters) · [Fake CLI](https://github.com/pingdotgg/t3code/blob/f28ced81b36027597c2fe45a1cc271e880975451/packages/provider-testing/src/fakeCli.ts)

Vibetonomy's published launcher chooses a platform binary, supplies its bundled Claude bridge and inherits terminal input/output. Its explicit binary selection and missing-component error are worth comparing when investigating stale installations. [Published launcher](https://cdn.jsdelivr.net/npm/@vibetonomy/agent@1.7.8/bin/launch.js) · [Package manifest](https://registry.npmjs.org/@vibetonomy%2fagent/1.7.8)
