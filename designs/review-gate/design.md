# No pull request merges without a TJ review of its exact head

| Fact | Value |
| --- | --- |
| Status | Accepted by Tommy, 2 Dec 2026, with the four questions in [section 9](#9-decided-by-tommy) decided |
| Level | Full: it changes what every agent may merge in every tjentic repository (B5) |
| Requirements | [#187](https://github.com/tjentic/tjentic/issues/187), approved by Tommy on 2 Dec 2026. This page links them and doesn't repeat them. |
| Item | [#187](https://github.com/tjentic/tjentic/issues/187) |
| Replaced by | Core step 3's [reviewed before ready](../core.md#63-step-3-codex-driver-and-relay) case, whose open points are in [#40](https://github.com/tjentic/tjentic/issues/40) |
| Scope | The Rust core in `tj/`, as `tj-listener review`; a pass-through `tj review` in the Python launcher, which runs every command until [core step 8](../core.md#68-step-8-cutover-to-one-tj); `scripts/verify_rulesets.py`; each public tjentic repository's `main` ruleset; the Renovate preset |
| Code read | `main` at `8a191a1`, 2 Dec 2026 |

### In 30 seconds

- `tj review <PR>` fetches the pull request's head and its merge base with the base branch, and checks the head out, detached, in a new linked worktree that it removes afterwards. The reviewer never runs in your folder.
- It runs two headless passes of the client you work in, on lane L4. The client's built-in reviewer goes first. Then a second pass applies the repository's selected conventions, and any review procedure its `.tjentic/config.toml` names, such as `review = "dev:review"`. It returns the findings as JSON in a fixed schema.
- TJ posts one comment naming the head and the range, then sets the `review` commit status on that head. The status is `success` only when no finding is rated a defect or a standards violation. A crash, a timeout or unreadable output sets `error`, which blocks the merge just like `failure`.
- Every public tjentic repository's `main` ruleset requires `review`. The Renovate app (ID 2740) bypasses it for pull requests, and Renovate then automerges only its pin group. The rulesets change only once `tj review` is released.
- The limit until TJ has its own GitHub App: the gate stops mistakes, not forgery. TJ sets `review` with your `gh` login, which an agent's shell also holds. The App is the [next step](#7-delivery).

---

## 1. The boundary

| Inside | Outside | Talks to |
| --- | --- | --- |
| `tj review`: the range, the checkout, the selection and conventions at the head, both reviewer passes, the verdict, the comment and the status | Marking pull requests ready, TJ's merge tool and `tj approve`, which belong to [core step 3](../core.md#63-step-3-codex-driver-and-relay) | `gh` as you: the pull request, its comments and commit statuses |
| The required `review` status and the Renovate bypass in each public repository's `main` ruleset, and the "Rulesets hold" check that keeps them there | `tjshell` and `voice`, which are private and can't have rulesets on the free plan (403, 2 Dec 2026) | `git`, to fetch from the repository's canonical URL |
| Renovate automerging only its pin group | Changing what `dev:review` and `dev:review-findings` say, a dev-standards pull request after this one is built ([decision 3](#9-decided-by-tommy)) | `claude -p` and `codex exec` |
| | Reviewing again only what changed since the last review: [requirement 1](https://github.com/tjentic/tjentic/issues/187) rules that out | The plugin copies `tj plugins update` installs, checked against the marketplace's pins |

---

## 2. The plan

```mermaid
sequenceDiagram
    participant A as Agent or you
    participant T as tj review
    participant G as GitHub (your gh)
    participant C as Client, headless
    A->>T: tj review 190
    T->>G: read PR: base, head, repository
    T->>T: fetch, merge base, detached worktree at head
    T->>T: selection and conventions at head, checked against pins
    T->>G: status review = pending on head
    T->>C: pass 1, built-in reviewer on base..head
    T->>C: pass 2, conventions and rating, JSON schema
    T->>G: one comment: head, range, findings
    T->>G: status review = success, failure or error on head
    T->>T: remove the worktree
```

### 2.1 The range and the checkout

- `tj review` takes a pull request as `N`, `#N`, `owner/repo#N` or a URL. `N` and `#N` name a pull request of the clone's own repository. Through your own `gh`, GitHub's REST API returns the pull request's repository and the commits its base branch and head are at, and the clone's own repository, after any rename. It runs from any folder of a clone of that repository, because the checkout borrows the clone's objects and plugin installs. In another folder it refuses, naming the repository.
- TJ reads `refs/pull/N/head` with `git ls-remote` and refuses the run when it isn't the head GitHub reported. It then fetches exactly that head and the base branch's head by commit ID from `https://github.com/<owner>/<repo>.git`, never from a remote's name, because a clone's `origin` can be stale, as this one's is, and without writing the clone's `FETCH_HEAD`. It works out the merge base with `git merge-base`. The range is `<merge base>..<head>`, as full commit IDs.
- The checkout is `git worktree add --detach` at the head, under `tjentic/reviews/<id>/` in your cache folder, removed with `git worktree remove --force` when the review ends, whatever its result. After each pass TJ checks that the worktree is still at the head and clean. If not, the review is `error`. That catches a reviewer that wrote to the tree, as the dev plugin's `codex_review.py` already checks.
- TJ checks the range itself, because the reviewers don't. Given a base of forty zeros, Claude's `/code-review` still reported `success` and reviewed something (2 Dec 2026).

### 2.2 The reviewer

| | Claude Code (2.1.334) | Codex (0.172.0) |
| --- | --- | --- |
| Pass 1, built in | `claude -p '/code-review <effort> <base>..<head>' --output-format json --no-session-persistence --setting-sources '' --settings '{"disableAllHooks":true}' --allowedTools '<read-only git commands>' --disallowedTools '<refused git options>' --model <m> --effort <e> --permission-mode dontAsk` | `codex -s read-only -a never exec review --base <merge base> --ephemeral --ignore-user-config -m <m> -c model_reasoning_effort=<e> -o <file>`, whose last message, the review, is written to `<file>` (tested with codex-cli 0.172, 2 Dec 2026) |
| What came back on a test repository | `"local_command": "code_review"` and a JSON array of `file`, `line`, `summary`, `failure_scenario` and `severity` (`important` or `nit`). It took 12 to 15 s. | Text: `- [P1] <title> — <path>:<lines>` and a body. It took 31 s. The app-server's `exitedReviewMode` item is a string too. |
| Pass 2, conventions and rating | `claude -p <prompt> --json-schema <schema> --output-format json`, with the same isolation flags and read-only tools. Its `structured_output` held the findings. It took 19 s. | `codex -s read-only -a never exec --output-schema <file> --ephemeral --ignore-user-config -o <file> -`. Its output matched the schema. It took 68 s. |

- **Which client.** Inside a session, `tj review` uses that session's client, which `Host.current` already identifies. From a shell, it needs `--host claude` or `--host codex`, as `tj plugins` does. Guessing would review with a client you didn't choose.
- **Model and effort.** A review is ordinary review: lane L4, fixed, with no flag to change it. TJ maps L4 with the Rust core's lane ladder, as `tj-listener lanes` prints it: Claude Sonnet at `high` and Codex's `terra` family at `high`, unless the `[lanes]` table of your `tjentic/config.toml` changes them. Codex's family is resolved to its newest release. The agent never picks a model.
- **Neither your profile nor the pull request's settings.** Claude loads no settings at all (`--setting-sources ''`): the head's `.claude/settings.json` is the pull request's, and it can allow tools or turn on MCP servers. Claude then doesn't load the head's `CLAUDE.md` either; it reads the head's instruction files as part of the change. It reads files inside the checkout without a rule, is refused outside it, and may run only `git diff`, `show`, `log`, `merge-base` and `rev-parse` (not `ls-files`, whose `-X<file>` reads a pattern file anywhere), never with `--output`, `--no-index`, `--ext-diff` or `--textconv`, which write or read any file or run a configured program. Each is refused by the shortest prefix git would accept for it, such as `Bash(git *--outp*)`, which matches anywhere in the command (tested 2 Dec 2026). A path outside the checkout (`/`, `../` or `~`, alone or after `=`) and `-O` or `--orderfile` are refused too, since `git diff` compares two such files as `--no-index` would without the option; the dogfood review of #189 found that gap. The build first loaded the project's settings, as this section proposed; the review of [#189](https://github.com/tjentic/tjentic/pull/189) found that the pull request controls them. Codex ignores your `config.toml` but still reads `AGENTS.md` and your sign-in.
- **No real TJ state.** TJ starts each pass with the parent session's identity variables removed, as `Host.child_environment` does. `XDG_STATE_HOME` (`LOCALAPPDATA` on Windows) points at the review's own folder, so a `tj` the reviewer runs finds no database. The client keeps no transcript.
- **The command block.** A Claude session that `tj claude` launches refuses `gh api` calls on commit statuses, through `--disallowedTools 'Bash(gh api *statuses*)'`. In a test on 2 Dec 2026 that rule refused the call and still allowed other `gh api` calls. Codex has no rule that matches a command's arguments, and the [plan](../../plans/migration/PLAN.md) records that gap.
- **Standard input.** Each pass gets its prompt as an argument or on standard input, which is then closed. A `codex exec` left with an open standard input waited for it and never finished (2 Dec 2026).
- **Deadline.** Each pass gets 30 minutes. At the deadline TJ kills the pass's process group, and the review is `error`.

### 2.3 Selection, conventions and the procedure

Which plugins apply, and where their files are, comes from the Python launcher until step 2h; the Rust core reads the files:

| Option | Chosen | Why |
| --- | --- | --- |
| The launcher's `session_selection`, `Catalog.resolved`, `published_tree` and `PackageTree.verify`, passed to Rust as each plugin's checked install | Yes, until [step 2h](../core.md#step-2h-http-on-tokio-the-marketplace-at-launch-and-plugin-revisions) | They are TJ's own rule for what a session loads: the default branch's selection plus what the checked-out branch adds, so a pull request can't drop a plugin to escape its rules. The launcher checks the clone you run `tj review` in, not the head, so a plugin the pull request adds applies only when you run it from that branch; step 2h, which reads the selection in the Rust core, can read it at the head. They also check that each installed copy matches the marketplace's pin, as `tj claude` does at launch. The Rust core has no install check, and step 2h replaces installs with the trees it downloads. |
| Rust step 2c, `revisions::Folder::conventions` | Its reader, on the installed copies | It reads a tree that is already on disk, and nothing puts one at `<plugin>/<commit>/` until step 2h. Reading a copy where the launcher found it uses the same reader and rule. |
| The dev plugin's `scripts/conventions.py` | No | It is a publisher's script, run from whatever version is installed. It doesn't check pins and reads only the checkout's own settings. [Requirement 7](https://github.com/tjentic/tjentic/issues/187) puts this step in TJ. |

From each selected plugin's checked copy, the Rust core reads every `skills/conventions/*/SKILL.md` with step 2c's reader, which drops the frontmatter and tags each as `<convention name="<plugin>:<name>">`. A copy that's missing, behind its pin or unreadable makes TJ refuse before it sets any status, and the message names `tj plugins update --host <client>`.

The procedure is the task skill that pass 2 follows, such as `dev:review`. TJ reads its `SKILL.md` from the same checked copy and puts it in pass 2's prompt. It says that TJ has already run the native reviewer and resolved the conventions, so the reviewer must not run them again. The repository chooses it in `.tjentic/config.toml`, which TJ reads at the base branch's head, so a pull request can't loosen its own review:

```toml
review = "dev:review"
review-documents = "documentation:review"
```

- `review` names the procedure for every pull request. `review-documents` names the one for a documentation-only change, where every changed path ends in `.md`, and falls back to `review`.
- Each value is `<plugin>:<skill>`. The plugin must be selected, and its copy must hold exactly one `skills/*/<skill>/SKILL.md`. Otherwise TJ refuses before it sets any status.
- With neither line, pass 2 applies the selected conventions with TJ's own instructions and no procedure.

Pass 2 always runs. In a repository with no selection, it only rates and structures pass 1's findings, so every repository gets the same schema and the same verdict rule.

### 2.4 The verdict

Pass 2 returns this shape. It is TJ's, and the same for both clients. Codex's `--output-schema` needs every property listed in `required`:

| Field | Values |
| --- | --- |
| `findings[]` | `file`, `line` (or null), `kind`, `severity`, `convention` (or null), `summary`, `consequence`, `native` (the pass 1 finding it keeps, or null) |
| `kind` | `defect`, `standards` or `preference` |
| `severity` | `CRITICAL`, `HIGH`, `MEDIUM` or `LOW`, as `dev:review-findings` defines them |
| `dismissed[]` | A pass 1 finding pass 2 dropped, with the reason |
| `gaps[]` | What the reviewer couldn't check |

- **Blocking.** A finding with kind `defect` or `standards` blocks. A `preference` doesn't. That is [requirement 4](https://github.com/tjentic/tjentic/issues/187)'s rule. Under `dev:review-findings` every rated finding is actionable, so in a repository that selects `dev`, any finding blocks.
- **Fail closed.** The review is `error` when either pass exits non-zero or times out, when Claude's result isn't `subtype: success` or has `is_error`, when pass 1 prints nothing, when pass 2's output doesn't parse into the shape above, or when the checkout moved or its `git status`, ignored files included, differs from the status straight after checkout (line endings or a filter can show files changed before any pass runs). TJ parses the shape into its wire types and refuses any field that is missing, unknown or of the wrong type, and any kind or severity the schema doesn't list. Clients have changed their review output before, so TJ never trusts that one did what it was asked.
- `gaps` and `dismissed` never block on their own, but the comment shows both, with pass 1's raw output in a collapsed block, so a reader can see what pass 2 dropped.

### 2.5 The comment and the status

- **Comment.** TJ posts one comment per run with `gh api repos/O/R/issues/N/comments`. It names the head and the range in full, the client, the model and effort, the procedure, and each plugin with its pinned commit. Then it lists the blocking findings, the rest, the dismissed ones, the gaps and pass 1's raw output. An earlier comment is never edited: each one records the head it reviewed.
- **Status.** TJ sets the status with `gh api repos/O/R/statuses/<head> -f context=review`. Its `target_url` is the comment's `html_url`, so the merge box links to the findings. The description stays within GitHub's 140 characters:

| State | When | Description |
| --- | --- | --- |
| `pending` | After the selection is checked, before pass 1 | `TJ is reviewing a1b2c3d..e4f5a6b with claude` |
| `success` | No blocking finding | `No blocking findings in a1b2c3d..e4f5a6b` |
| `failure` | One or more blocking findings | `3 blocking findings in a1b2c3d..e4f5a6b: 2 defects, 1 standards finding` |
| `error` | Section 2.4's fail-closed cases | `Review did not finish: <reason>`, cut to fit |

- A status belongs to one commit, so a new push leaves the new head with no `review` status, and the ruleset blocks the merge ([requirement 4](https://github.com/tjentic/tjentic/issues/187)). A `pending` left by a killed `tj` blocks too.
- `tj review` exits 0 for `success`, 1 for `failure` and 2 for `error`, and prints the verdict and the comment's URL. A refusal before any status also exits 2, with the message, so 1 always means a finding blocks the merge. `SIGTERM` and `SIGHUP` stop a review as Ctrl-C does (`ctrlc`'s `termination` feature).

### 2.6 The rulesets and Renovate

- **Which repositories.** On 2 Dec 2026, `gh repo list tjentic` showed 17 public repositories, each with one active `main` ruleset and no bypass actors in any of them. The private `tjshell` and `voice` can't have rulesets on the free plan.
- **The change, per repository.** Add `{"context": "review"}` to `required_status_checks`. Add the bypass actor `{"actor_id": 2740, "actor_type": "Integration", "bypass_mode": "pull_request"}`. `gh api /apps/renovate` gives ID 2740 for Mend's Renovate app, which authors and merges the pin pull requests (`marketplace` #20 and #21). `pull_request` limits the bypass to merging pull requests, so Renovate still can't push to `main`. The [rulesets API](https://docs.github.com/en/rest/repos/rules?apiVersion=2022-11-28) lists `Integration` as a bypass actor type.
- **Pin-only.** A bypass applies to an actor, not to a pull request's content, and today's preset automerges every Renovate update (`"automerge": true` in `renovate-config/default.json`). So the preset changes first: automerge stays on only for the "tjentic publisher pins" group. Renovate's other pull requests then need `tj review` like any other. `marketplace` sets `"platformAutomerge": true`, so GitHub's own auto-merge would wait for a `review` that never comes. It moves to Renovate's API merge, `false`, like the preset.
- **The check that keeps it.** `scripts/verify_rulesets.py` ("Rulesets hold") also requires `review` and exactly that bypass in every public repository. It leaves `review` out of its rule that a required check must have run on the latest merged pull request, because a Renovate merge has no `review` status.

---

## 3. Decisions

| # | Question | Chosen | Rejected because |
| --- | --- | --- | --- |
| D1 | Where the reviewer runs | A detached linked worktree of the clone you run `tj review` in, at the head, removed afterwards | A fresh clone each time: slower, and it would miss the clone's plugin installs that the selection check reads. The caller's folder: that is how [#184](https://github.com/tjentic/tjentic/pull/184)'s review went wrong. |
| D2 | The built-in reviewer | `claude -p '/code-review …'` and `codex exec review`, both headless | Claude's `--safe-mode`: its help says it drops `CLAUDE.md`, and it dropped a `--plugin-dir` plugin when tried. `codex review`: it has no `--ephemeral` and no `--ignore-user-config`. |
| D3 | How findings become structured | A second pass of the same client, with TJ's JSON schema | Parsing Codex's `[P1]` text: undocumented, and it changes with Codex. Using Claude's array alone: it covers one client, has no rating and no conventions. |
| D4 | Conventions | The launcher's selection and pin checks, read by the Rust 2c reader (2.3) | `conventions.py`, as 2.3 says |
| D9 | Where the code lives | The Rust core, as `tj-listener review`, with `tj review` a pass-through ([section 8](#8-where-the-code-lives)) | The Python launcher, where the first build put it: Tommy's rule puts new code in the Rust core (2 Dec 2026, [#195](https://github.com/tjentic/tjentic/pull/195)) |
| D5 | The client from a shell | `--host` required | A default would review with a client nobody chose |
| D6 | Lane | L4, fixed | A flag would let the agent being reviewed pick its reviewer's model |
| D7 | A crashed or unreadable review | `error` status, which blocks | No status also blocks, but it says nothing in the merge box |
| D8 | Renovate's exemption | A `pull_request` bypass for app 2740, with automerge limited to the pin group | An exemption by branch name: a ruleset matches only the base branch, never the head |

---

## 4. What could go wrong

| Risk | What is done about it |
| --- | --- |
| An agent sets `review` itself with `gh api`, since it acts as you | Accepted until TJ's GitHub App ([decision 2](#9-decided-by-tommy)). The gate stops an agent that never reviewed, or reviewed the wrong folder, as happened on #184. It doesn't stop one that forges the status on purpose. Claude sessions that TJ launches refuse `gh api` calls on statuses; Codex has no such rule. |
| The rulesets change before `tj review` is installed, and nothing can merge | [Running it](#6-running-it) changes them last, after the installed `tj review` has passed a pull request with each client |
| Pin pull requests stop moving | The bypass, the preset change and the "Rulesets hold" check (2.6). The first pin pull request after the change is watched until it merges. |
| GitHub's auto-merge doesn't honour the bypass | `marketplace` moves to Renovate's API merge first. Rollout step 5 checks that the first pin pull request merges unattended. |
| Codex's `terra` family is hidden from Codex's model list, which the launcher reads without hidden models. On 2 Dec 2026 `gpt-5.6-terra` was hidden here. | `tj review --host codex` refuses before setting any status, naming the lane and the model. The lane mapping is the launcher's, not this change's. |
| The pull request's own settings run code in the review | Claude loads no settings and its hooks are off. Codex runs a plugin's hooks only once you've approved them. Both passes are read-only. Git in the checkout, TJ's and the passes', looks for hooks in an empty folder and runs no file monitor: `git worktree add` runs your clone's `post-checkout` hook inside the new checkout, where a hook that installs dependencies would run the pull request's code (tested with git 2.56 after the built-in review of #189). |
| The pull request's text steers the reviewer to read a secret, which the comment then publishes | Claude is refused reads outside the checkout. Codex's read-only sandbox still reads the whole disk, so `tj review --host codex` of a stranger's pull request can leak what your account can read. Review a stranger's pull request with Claude until TJ runs the reviewer in its own sandbox. |
| The clone's own default branch is behind GitHub's | The selection is the launcher's: the clone's default branch plus what its checked-out branch adds. The procedure is read at the base head GitHub reports. When they disagree, the review refuses before any status, saying the procedure's plugin isn't selected; fetching the default branch fixes it. |
| The reviewer labels a serious defect `preference`, or the pull request steers it to | Accepted: only the kind blocks ([requirement 4](https://github.com/tjentic/tjentic/issues/187)). The comment shows every finding with its severity, and the built-in output beside it. |
| Reviewer text in the comment mentions someone or loads an image that carries data away | Reviewer text in the tables and lists is one line, with `@` made inert and images and HTML escaped. The built-in output is in a code block. |
| A head that someone retargets to another base keeps its status | Accepted until core step 3's merge tool. The comment names the range, so a reader can see it. |
| A large pull request runs past 30 minutes | `error`, saying it timed out. Split the pull request. |
| Model cost | Each review is two L4 passes. Test runs cost $0.04 to $0.13 for each Claude pass. |

---

## 5. The tests

Integration tests in `tj/tests/it/review.rs` use a fake `gh`, `claude` and `codex` on `PATH` (Rust programs in `tj/tests/it/fixtures/`, compiled by the test as the existing `gh` fake is) and a local bare repository standing in for GitHub. Unit tests sit beside the code they test. Native tests use the installed `tj` and the real clients on a disposable repository.

| Acceptance case ([#187](https://github.com/tjentic/tjentic/issues/187)) | Passes when | Tier |
| --- | --- | --- |
| A review from a different worktree still reviews the PR's own files | Run from a worktree on another branch, with different files, both fake clients record a working folder that is a new worktree at the head. They see the head's files, the range is the merge base to the head, and the folder is gone afterwards, also after a failed pass. | Unit, and native once per client |
| A push after a passing review blocks the merge until `tj review` passes again | The status names the exact head. On a disposable repository with the ruleset, `gh pr merge` is refused after a new push and succeeds after a new `tj review`. | Unit for the status, native for the ruleset |
| A repository selecting no standards gets a native review and a status | With no selection, pass 2's prompt holds no `<convention` tag, and the status is set | Unit |
| A PR in a repository selecting `dev` and `python` is checked against both | Pass 2's prompt holds every convention of both fixture plugins, once, and the `dev:review` procedure. Run on a real tjentic pull request, the comment lists both plugins with their pins. | Unit, and native |
| A Renovate pin PR merges without a review | `verify_rulesets.py`, given each repository's rules, refuses a missing `review` and any other bypass. After the rollout, the next pin pull request merges with no `review` status. | Unit for the script, then watched in rollout step 7 |

Fail-closed cases, unit tests on both clients:

- A pass that exits 1 or is killed at a shortened deadline sets `error`.
- Claude reporting `is_error` sets `error`.
- Output that is missing a field, or has an unknown one, sets `error`.
- A reviewer that writes a file into the checkout sets `error`.
- A head that differs from GitHub's refuses the run before any status is set.
- A plugin copy that is behind its pin refuses the run before any status is set.
- A `defect` blocks, a `standards` finding blocks, and a lone `preference` passes.

---

## 6. Running it

1. Build `tj review` (step 1 below) and merge it once `tj review` has passed its own pull request with both clients. On this repository the status isn't required yet.
2. Release: the merge reaches every installed `tj` through its [self-update](../self-update.md). Run the installed `tj review` on a disposable pull request with each client, and watch both a `success` and a `failure` reach GitHub.
3. `renovate-config`: automerge only the pin group. `marketplace`: remove `platformAutomerge`. Each tjentic repository that selects `dev` adds `review = "dev:review"` to its `.tjentic/config.toml`. All are ordinary pull requests.
4. Change the rulesets. `scripts/require_review.py` writes each repository's current ruleset to `~/.cache/tjentic/rulesets/<repo>.json`, then updates it with `gh api -X PUT` as Tommy, a repository admin.
5. Merge the `verify_rulesets.py` change. Its check now passes, because step 4 is done.
6. Check on a disposable pull request in this repository that `gh pr merge` is refused without `review`.
7. Watch the next Renovate pin pull request merge with no review.

Rollback: `scripts/require_review.py --restore` writes back the saved rulesets, and the preset change is reverted. Nothing else is shared state.

---

## 7. Delivery

| Step | Pull request | State |
| --- | --- | --- |
| This design | [#189](https://github.com/tjentic/tjentic/pull/189), `Refs #187` | Accepted 2 Dec 2026 |
| 1. `tj-listener review` and its pass-through `tj review`, the command block on statuses for Claude, the tests and `docs/workflows/README.md` | [#189](https://github.com/tjentic/tjentic/pull/189) | Built in Rust, in review |
| 2. `dev:review` keeps only judgment, and a re-review covers the whole pull request | dev-standards, not opened | After step 1 is released |
| 3. Renovate preset and `marketplace` | Not opened | After step 1 is released |
| 4. `require_review.py`, `verify_rulesets.py` and the ruleset change | Not opened | After step 3 |
| 5. TJ's own GitHub App sets `review` as a check run, and each ruleset pins it by `integration_id` | Not designed | Next, after step 4 |

---

## 8. Where the code lives

Tommy's rule, 2 Dec 2026 ([#195](https://github.com/tjentic/tjentic/pull/195)): new code goes in the Rust core, and the Python launcher gets only a pass-through that calls it, until core step 8 removes the launcher. The first build of this design was in Python; it moved to Rust in the same pull request.

- **`tj review`, in Python,** parses nothing of its own. It finds the client (`--host` or the session's), runs the launcher's existing plugin check for that client in the clone, and runs `tj-listener review` with the arguments, the client and each checked plugin as `--plugin <name>=<commit>=<folder>`. That last part is marked as replaced by step 2h, when the Rust core reads its own trees. Python ignores Ctrl-C while the listener runs and hands it a `SIGTERM` or `SIGHUP` it gets, so the listener can stop the reviewer and set `error`; a listener killed outright exits 2.
- **The status block** for Claude stays in the launcher's `tj claude` arguments, as a fix to how it starts sessions.
- **Everything else is `tj-listener review`**, which exits 0, 1 or 2 as [2.5](#25-the-comment-and-the-status) says.

The answers to the [Rust design checklist](https://github.com/tjentic/rust-standards/blob/2b8887b1dc029606cd8202e7a38ba68f13ca46e7/plugins/rust/skills/conventions/design-checklist/SKILL.md):

| Decision | Answer |
| --- | --- |
| Crates | The existing `tj-listener` package |
| Modules | `domain::review` holds the model: `Candidate`, `Location`, `Finding`, `Dismissal`, `Findings`, `Kind`, `Severity`, `Status`, `Skill`, `Change`, `Procedures`, `Procedure`, `Standards`, `Reviewer` (the client, lane, model and effort), `Brief`, pass 2's instructions, and `Report` with its `Outcome`. `domain::review::ports` holds `Passes`, `Forge` and `Checkout`; `domain::review::service` holds `review`, the use case from `pending` to the result. `github::pull` adapts `gh` for one pull request: reading it, commenting and setting the status, with the comment's Markdown in `github::pull::comment`; the REST exchange it shares with `github::issues` moves to `github::api`. `headless` adapts the clients' headless modes, one pass under a deadline, with `headless::claude` and `headless::codex`. `worktree` gains the fetch, the changed paths and `worktree::Detached`, the review's checkout. `project::review` reads the `review` lines of `.tjentic/config.toml` at a commit. `revisions` gains `Tree`, one revision's files wherever they are, with its conventions and task skills. `history::codex::AppServer` gains `models`. `cli::review` is the command. No shared bucket. |
| Visibility | `tj-listener` is a binary with a library, so the library's items the command uses are `pub`, the rest `pub(crate)` or private, as the crate already does |
| Wiring | `cli::review` reads the arguments, the environment and the user's lane ladder, installs the Ctrl-C handler, builds `github::pull::Pull`, the client's `headless` passes and the `Detached` checkout in a scratch folder, and passes them to `service::review`. `main` returns the exit code of the `Status` it set. |
| Values | `Candidate` (merge base and head, each a `forge::Oid`, so a full ID by construction). `Skill` (`<plugin>:<skill>`, `SkillError`). `Finding` and its `Location` refuse a blank summary or file (`Blank`), and the `headless` wire types refuse a rating the schema doesn't list (`FindingsError`). |
| Entities, aggregates, events | None: a review stores nothing, and nobody reacts to one except GitHub |
| State | `Status`: `Pending`, `Success`, `Failure`, `Error`, the commit status states. `service::review` moves `Pending` to one of the other three, and any failure after `Pending` sets `Error`. |
| Behaviour | `Findings::blocking` and `Findings::status`, `Kind::blocks`, `Status::exit_code`, `Candidate::range`, `Change::is_documentation`, `Procedures::for_change`, `Report`'s verdict line, `Family::newest` (the newest release in Codex's catalog), `Brief`'s `Display`, `Worktree::fetch_pull`, `Worktree::change`, `Worktree::detach` and `Tree::task`. Free functions: `service::review`, which has no single receiver, and `project::review::procedures`, which reads one file of a repository at one commit. |
| Ports | `Passes` (two real implementations, Claude and Codex), `Forge` (GitHub, an external boundary) and `Checkout` (the worktree on disk, checked after each pass). None exists only to be mocked. The deadline and the interrupt flag are passed in. |
| Wire types | `headless` owns pass 2's JSON (`Returned`, with `deny_unknown_fields` and every field required) and Claude's result (`Outcome`); `github::pull` owns GitHub's pull request, repository and comment replies; `project::review` owns the TOML table; `history::codex` owns the model catalog page. Each converts with `TryFrom` at the edge. No domain type derives serde. The JSON schema handed to the clients is a constant beside the wire type, and a unit test checks that they agree. |
| Storage | None |
| Error enums | `SkillError`, `ProceduresError`, `FindingsError` (unreadable output), `PassError` (would not start, failed, timed out, interrupted, lost, unreadable output), `CheckoutError` (changed, or unreadable), `Unfinished` (either of those, which ends the review with `error`), `Blank` (a finding with no file or summary), `ForgeError` (`gh` failed or replied badly), `github::pull::NamedError` and `ReadError`, `FetchError`, `DetachError`, `TaskError` (step 2c's `ReadError`, or a procedure that is missing or not unique), `ReleaseError` (Codex reports no release) and `service::ReviewError` (`Forge` before or after the passes). A pass's error becomes `Error` with a comment; a `Forge` error after `Pending` makes one more attempt at `Error` and is returned. |
| Panics | None beyond `expect` on states the code makes impossible, each with its reason |
| Crates compared | **Stopping a pass and everything it started:** `process-wrap` 11.0 (Nov 2026, 149 dependents; process groups on Unix and job objects on Windows), chosen; `command-group` 5.0 (Nov 2023, 86), which its authors replaced with `process-wrap`; std's `process_group` alone, which can't kill a group or a Windows tree. **Ctrl-C:** `ctrlc` 3.5 (Nov 2026, 2,526 dependents, Unix and Windows), chosen; `signal-hook` 0.4 (Oct 2026, 1,492), Unix only. **The cache folder:** `dirs` 7.0 (Sep 2026, 11,543 dependents), chosen; `directories` 6.0 (Jan 2025, 3,299) and `etcetera` 0.11 (Oct 2025, 264). **The scratch folder, removed when dropped:** `tempfile`, already a test dependency. **JSON, TOML, CLI, errors:** the crate's `serde_json`, `toml`, `clap` and `thiserror`. **GitHub:** `gh`, as `github::issues` does. |
| Tests | [Section 5](#5-the-tests): integration tests in `tj/tests/it/review.rs`; unit tests for `Findings`, `Kind`, `Skill`, `Procedures`, `Brief`, the comment's escaping, the wire conversion and `Family::newest` beside their code. |
| Toolchain | Three new dependencies, `process-wrap`, `ctrlc` and `dirs`, and `tempfile` moves from the test dependencies. No change to the edition, the pin, the features or the gate. No `unsafe`. |

---

## 9. Decided by Tommy

All four were decided on 2 Dec 2026.

- [x] **1. How `tj review` chooses its procedure.** An explicit line in `.tjentic/config.toml`, such as `review = "dev:review"`. With no line, TJ's default applies: the built-in reviewer plus the selected conventions ([2.3](#23-selection-conventions-and-the-procedure)). Detection from the selected plugins was rejected because it can surprise: selecting `dev` for its conventions would change how every pull request is reviewed, and so would a publisher adding a review task.
- [x] **2. What stops an agent from setting `review` itself.** The vision's blanket "TJ never uses a bot identity" is lifted, in a separate pull request. TJ may have its own GitHub App, used only by TJ's code, for checks it has verified, such as `review`, and for approvals Tommy gives with `tj approve`. Agents never hold its key. The gate is built now as designed, with the command block for Claude. The App is the next step ([delivery](#7-delivery)): it posts `review` as a check run, which only an app can create, and each ruleset pins it with `integration_id`, so only the App's result counts. Until then the gate stops mistakes, not forgery. A refusal of `gh api …/statuses` is only a guardrail, since the shell holds your token. A record only TJ's runtime writes can't be forged from a sandbox, but GitHub can't see it, so it can't stop a merge made outside TJ.
- [x] **3. dev-standards.** `dev:review` keeps only judgment, and a re-review always covers the whole pull request. That is a separate dev-standards pull request, after this code is built.
- [x] **4. Renovate's other updates.** Only pin moves bypass the gate. Dependency and lock-file updates wait for `tj review` like any other pull request.

---

## 10. Status and change log

Status: Accepted by Tommy, 2 Dec 2026.

<details>
<summary>Change log</summary>

| Date | Change |
| --- | --- |
| 2 Dec 2026 | Moved to the Rust core before merging, by Tommy's rule ([#195](https://github.com/tjentic/tjentic/pull/195)): [section 8](#8-where-the-code-lives) and D9. The behaviour the Python build settled is kept. |
| 2 Dec 2026 | Built in #189. Claude loads no settings, since the pull request controls the checkout's; any failure after `pending` sets `error`; renames count both paths for the documents-only choice |
| 2 Dec 2026 | Accepted by Tommy, with the four open questions decided as [section 9](#9-decided-by-tommy) records: the `review` lines in `.tjentic/config.toml`, the interim limit and TJ's GitHub App as the next step, the dev-standards change, and pin-only bypass |
| 2 Dec 2026 | Proposed |

</details>

Not verified:

- A ruleset accepting app 2740 as a bypass actor; no ruleset was changed.
- GitHub's auto-merge ignoring a bypass.
- Whether the free plan allows pinning a check's source.
- `tj review` on Windows.
- Whether Codex, with `--ignore-user-config`, still reads the head's `.codex/config.toml`.
- How either client's built-in reviewer handles a large pull request.

The client commands in [2.2](#22-the-reviewer) were run on 2 Dec 2026 against a two-commit test repository, with Claude Code 2.1.334 and Codex 0.172.0. The rulesets, the repositories and the Renovate app were read with `gh api` the same day.

Sources, read 2 Dec 2026: [#187](https://github.com/tjentic/tjentic/issues/187), [#40](https://github.com/tjentic/tjentic/issues/40), [`VISION.md`](../../VISION.md), [`AGENTS.md`](../../AGENTS.md), the [core design](../core.md)'s step 3 and open questions, the [self-update design](../self-update.md), `src/tjentic/` (`cli.py`, `standards.py`, `plugins/`, `hosts/`, `workflows/lanes.py`, `sessions/codex.py`, `tracker.py`), `scripts/verify_rulesets.py`, `tj/src/revisions.rs`, `tj/src/cli/selection.rs`, the dev plugin's `dev:review`, `dev:review-findings`, `scripts/conventions.py` and `codex_review.py`, `renovate-config`'s `default.json`, `marketplace`'s `renovate.json`, GitHub's [rulesets API](https://docs.github.com/en/rest/repos/rules?apiVersion=2022-11-28) and [available rules](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-rulesets/available-rules-for-rulesets), and the design plugin's `design:levels`, `design:approach` and `design:write`.
