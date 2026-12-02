# No pull request merges without a TJ review of its exact head

| Fact | Value |
| --- | --- |
| Status | Proposed, 2 Dec 2026 |
| Level | Full: it changes what every agent may merge in every tjentic repository (B5) |
| Requirements | [#187](https://github.com/tjentic/tjentic/issues/187), approved by Tommy on 2 Dec 2026. This page links them and doesn't repeat them. |
| Item | [#187](https://github.com/tjentic/tjentic/issues/187) |
| Replaced by | Core step 3's [reviewed before ready](../core.md#63-step-3-codex-driver-and-relay) case, whose open points are in [#40](https://github.com/tjentic/tjentic/issues/40) |
| Scope | The Python launcher in `src/tjentic`, which runs every command until [core step 8](../core.md#68-step-8-cutover-to-one-tj); `scripts/verify_rulesets.py`; each public tjentic repository's `main` ruleset; the Renovate preset |
| Code read | `main` at `8a191a1`, 2 Dec 2026 |

### In 30 seconds

- `tj review <PR>` fetches the pull request's head and its merge base with the base branch, and checks the head out, detached, in a new linked worktree that it removes afterwards. The reviewer never runs in your folder.
- It runs two headless passes of the client you work in, on lane L4. The client's built-in reviewer goes first. Then a second pass applies the repository's selected conventions and returns the findings as JSON in a fixed schema.
- TJ posts one comment naming the head and the range, then sets the `review` commit status on that head. The status is `success` only when no finding is rated a defect or a standards violation. A crash, a timeout or unreadable output sets `error`, which blocks the merge just like `failure`.
- Every public tjentic repository's `main` ruleset requires `review`. The Renovate app (ID 2740) bypasses it for pull requests, and Renovate then automerges only its pin group. The rulesets change only once `tj review` is released.
- Two decisions are Tommy's: how a repository chooses its review procedure ([open question 1](#9-open-questions)), and what stops an agent from setting `review` itself, since it uses your `gh` login ([open question 2](#9-open-questions)).

---

## 1. The boundary

| Inside | Outside | Talks to |
| --- | --- | --- |
| `tj review`: the range, the checkout, the selection and conventions at the head, both reviewer passes, the verdict, the comment and the status | Marking pull requests ready, TJ's merge tool and `tj approve`, which belong to [core step 3](../core.md#63-step-3-codex-driver-and-relay) | `gh` as you: the pull request, its comments and commit statuses |
| The required `review` status and the Renovate bypass in each public repository's `main` ruleset, and the "Rulesets hold" check that keeps them there | `tjshell` and `voice`, which are private and can't have rulesets on the free plan (403, 2 Dec 2026) | `git`, to fetch from the repository's canonical URL |
| Renovate automerging only its pin group | Changing what `dev:review` or `dev:review-findings` say; [open question 3](#9-open-questions) lists where they disagree with the requirements | `claude -p` and `codex exec` |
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

- `tj review` takes a pull request as `N`, `#N`, `owner/repo#N` or a URL. `N` and `#N` name a pull request of the clone's own repository. [`references.py`](../../src/tjentic/references.py) parses the other two forms. `gh pr view` returns its repository, base branch and head commit. It runs from any folder of a clone of that repository, because the checkout borrows the clone's objects and plugin installs. In another folder it refuses, naming the repository.
- TJ fetches `refs/pull/N/head` and the base branch from `https://github.com/<owner>/<repo>.git`, never from a remote's name, because a clone's `origin` can be stale, as this one's is. It then works out the merge base with `git merge-base`. The range is `<merge base>..<head>`, as full commit IDs. A head that doesn't match the one GitHub reported refuses the run.
- The checkout is `git worktree add --detach` at the head, under `~/.cache/tjentic/reviews/<id>/`, removed with `git worktree remove --force` in a `finally`. After each pass TJ checks that the worktree is still at the head and clean. If not, the review is `error`. That catches a reviewer that wrote to the tree, as the dev plugin's `codex_review.py` already checks.
- TJ checks the range itself, because the reviewers don't. Given a base of forty zeros, Claude's `/code-review` still reported `success` and reviewed something (2 Dec 2026).

### 2.2 The reviewer

| | Claude Code (2.1.334) | Codex (0.172.0) |
| --- | --- | --- |
| Pass 1, built in | `claude -p '/code-review <effort> <base>..<head>' --output-format json --no-session-persistence --setting-sources project --settings '{"disableAllHooks":true}' --model <m> --effort <e> --permission-mode dontAsk` | `codex -s read-only -a never exec review --base <merge base> --ephemeral --ignore-user-config -m <m> -c model_reasoning_effort=<e>` |
| What came back on a test repository | `"local_command": "code_review"` and a JSON array of `file`, `line`, `summary`, `failure_scenario` and `severity` (`important` or `nit`). It took 12 to 15 s. | Text: `- [P1] <title> — <path>:<lines>` and a body. It took 31 s. The app-server's `exitedReviewMode` item is a string too. |
| Pass 2, conventions and rating | `claude -p <prompt> --json-schema <schema> --output-format json`, with the same isolation flags and read-only tools. Its `structured_output` held the findings. It took 19 s. | `codex -s read-only -a never exec --output-schema <file> --ephemeral --ignore-user-config -o <file> -`. Its output matched the schema. It took 68 s. |

- **Which client.** Inside a session, `tj review` uses that session's client, which `Host.current` already identifies. From a shell, it needs `--host claude` or `--host codex`, as `tj plugins` does. Guessing would review with a client you didn't choose.
- **Model and effort.** A review is ordinary review: lane L4, fixed, with no flag to change it. TJ maps L4 as `tj handoff` does in [`lanes.py`](../../src/tjentic/workflows/lanes.py): Claude Sonnet at `high`, and Codex's `terra` family at your `lanes.toml` effort, resolved to its newest release. The agent never picks a model.
- **Project instructions, not your profile.** Claude loads only the project's settings and the `CLAUDE.md` files at the head. Without `project`, it dropped the project's `CLAUDE.md`. With it, a `SessionStart` hook in the head's `.claude/settings.json` ran, until `disableAllHooks` stopped it (both tested 2 Dec 2026). Codex ignores your `config.toml` but still reads `AGENTS.md` and your sign-in.
- **No real TJ state.** TJ starts each pass with the parent session's identity variables removed, as `Host.child_environment` does. `XDG_STATE_HOME` (`LOCALAPPDATA` on Windows) points at the review's own folder, so a `tj` the reviewer runs finds no database. The client keeps no transcript.
- **Standard input.** Each pass gets its prompt as an argument or on standard input, which is then closed. A `codex exec` left with an open standard input waited for it and never finished (2 Dec 2026).
- **Deadline.** Each pass gets 30 minutes. At the deadline TJ kills the pass's process group, and the review is `error`.

### 2.3 Selection, conventions and the procedure

TJ resolves the selection with the Python launcher's existing code, not the dev plugin's `scripts/conventions.py` and not the Rust core:

| Option | Chosen | Why |
| --- | --- | --- |
| The launcher's `session_selection`, `Catalog.resolved`, `published_tree` and `PackageTree.verify` | Yes | They are TJ's own rule for what a session loads: the default branch's selection plus what the head adds, so a pull request can't drop a plugin to escape its rules. They also check that each installed copy matches the marketplace's pin, as `tj claude` does at launch. |
| Rust step 2c, `revisions::Folder::conventions` | No | It reads a tree that is already on disk, and nothing puts one there until [step 2h](../core.md#step-2h-http-on-tokio-the-marketplace-at-launch-and-plugin-revisions). No `tj-listener` command prints it. |
| The dev plugin's `scripts/conventions.py` | No | It is a publisher's script, run from whatever version is installed. It doesn't check pins and reads only the checkout's own settings. [Requirement 7](https://github.com/tjentic/tjentic/issues/187) puts this step in TJ. |

From each selected plugin's checked copy, TJ reads every `skills/conventions/*/SKILL.md`, drops the frontmatter by step 2c's line rule, and tags each as `<convention name="<plugin>:<name>">`, as step 2c does. A copy that's missing, behind its pin or unreadable makes TJ refuse before it sets any status, and the message names `tj plugins update --host <client>`.

The procedure is the task skill that pass 2 follows, such as `dev:review`. TJ reads its `SKILL.md` from the same checked copy and puts it in pass 2's prompt. It says that TJ has already run the native reviewer and resolved the conventions, so the reviewer must not run them again. A documentation-only change is one where every changed path ends in `.md`. How a repository chooses its procedure is [open question 1](#9-open-questions). Until Tommy decides, the build follows [requirement 2](https://github.com/tjentic/tjentic/issues/187): `dev:review` where `dev` is selected, and `documentation:review` for a documentation-only change where `documentation` is.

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
- **Fail closed.** The review is `error` when either pass exits non-zero or times out, when Claude's result isn't `subtype: success` or has `is_error`, when pass 1 prints nothing, when pass 2's output doesn't parse into the shape above, or when the checkout moved. TJ parses the shape into frozen dataclasses and refuses any field that is missing, unknown or of the wrong type. Clients have changed their review output before, so TJ never trusts that one did what it was asked.
- `gaps` and `dismissed` never block on their own, but the comment shows both, with pass 1's raw output in a collapsed block, so a reader can see what pass 2 dropped.

### 2.5 The comment and the status

- **Comment.** TJ posts one comment per run with `gh api repos/O/R/issues/N/comments`. It names the head and the range in full, the client, the model and effort, the procedure, and each plugin with its pinned commit. Then it lists the blocking findings, the rest, the dismissed ones, the gaps and pass 1's raw output. An earlier comment is never edited: each one records the head it reviewed.
- **Status.** TJ sets the status with `gh api repos/O/R/statuses/<head> -f context=review`. Its `target_url` is the comment's `html_url`, so the merge box links to the findings. The description stays within GitHub's 140 characters:

| State | When | Description |
| --- | --- | --- |
| `pending` | After the selection is checked, before pass 1 | `TJ is reviewing a1b2c3d..e4f5a6b with Claude Code` |
| `success` | No blocking finding | `No blocking findings in a1b2c3d..e4f5a6b` |
| `failure` | One or more blocking findings | `3 blocking findings in a1b2c3d..e4f5a6b: 2 defects, 1 standards` |
| `error` | Section 2.4's fail-closed cases | `Review did not finish: <reason>`, cut to fit |

- A status belongs to one commit, so a new push leaves the new head with no `review` status, and the ruleset blocks the merge ([requirement 4](https://github.com/tjentic/tjentic/issues/187)). A `pending` left by a killed `tj` blocks too.
- `tj review` exits 0 for `success`, 1 for `failure` and 2 for `error`, and prints the verdict and the comment's URL. A refusal before any status exits 1 with `tj: <message>`, as every `tj` command does.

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
| D4 | Conventions | The launcher's selection and pin checks (2.3) | The Rust 2c reader and `conventions.py`, as 2.3 says |
| D5 | The client from a shell | `--host` required | A default would review with a client nobody chose |
| D6 | Lane | L4, fixed | A flag would let the agent being reviewed pick its reviewer's model |
| D7 | A crashed or unreadable review | `error` status, which blocks | No status also blocks, but it says nothing in the merge box |
| D8 | Renovate's exemption | A `pull_request` bypass for app 2740, with automerge limited to the pin group | An exemption by branch name: a ruleset matches only the base branch, never the head |

---

## 4. What could go wrong

| Risk | What is done about it |
| --- | --- |
| An agent sets `review` itself with `gh api`, since it acts as you | Open: [open question 2](#9-open-questions). Until then the gate stops an agent that never reviewed, or reviewed the wrong folder, as happened on #184. It doesn't stop one that forges the status on purpose. |
| The rulesets change before `tj review` is installed, and nothing can merge | [Running it](#6-running-it) changes them last, after the installed `tj review` has passed a pull request with each client |
| Pin pull requests stop moving | The bypass, the preset change and the "Rulesets hold" check (2.6). The first pin pull request after the change is watched until it merges. |
| GitHub's auto-merge doesn't honour the bypass | `marketplace` moves to Renovate's API merge first. Rollout step 5 checks that the first pin pull request merges unattended. |
| Codex's `terra` family is hidden from Codex's model list, which the launcher reads without hidden models. On 2 Dec 2026 `gpt-5.6-terra` was hidden here. | `tj review --host codex` refuses before setting any status, naming the lane and the model. The lane mapping is the launcher's, not this change's. |
| The pull request's own settings run code in the review | Claude's hooks are switched off. Codex runs a plugin's hooks only once you've approved them. Both passes are read-only. |
| A head that someone retargets to another base keeps its status | Accepted until core step 3's merge tool. The comment names the range, so a reader can see it. |
| A large pull request runs past 30 minutes | `error`, saying it timed out. Split the pull request. |
| Model cost | Each review is two L4 passes. Test runs cost $0.04 to $0.13 for each Claude pass. |

---

## 5. The tests

Unit tests use a fake `gh`, `claude` and `codex` on `PATH` (Python scripts in `tests/fixtures/`, as the existing client fakes are) and a local bare repository standing in for GitHub. Native tests use the installed `tj` and the real clients on a disposable repository.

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
3. `renovate-config`: automerge only the pin group. `marketplace`: remove `platformAutomerge`. Both are ordinary pull requests.
4. Change the rulesets. `scripts/require_review.py` writes each repository's current ruleset to `~/.cache/tjentic/rulesets/<repo>.json`, then updates it with `gh api -X PUT` as Tommy, a repository admin.
5. Merge the `verify_rulesets.py` change. Its check now passes, because step 4 is done.
6. Check on a disposable pull request in this repository that `gh pr merge` is refused without `review`.
7. Watch the next Renovate pin pull request merge with no review.

Rollback: `scripts/require_review.py --restore` writes back the saved rulesets, and the preset change is reverted. Nothing else is shared state.

---

## 7. Delivery

| Step | Pull request | State |
| --- | --- | --- |
| This design | Draft, `Refs #187` | Proposed |
| 1. `tj review`, its tests and `docs/workflows/README.md` | Not opened | Waits for this design |
| 2. Renovate preset and `marketplace` | Not opened | After step 1 is released |
| 3. `require_review.py`, `verify_rulesets.py` and the ruleset change | Not opened | After step 2 |

---

## 8. Python checklist

The answers to the [Python design checklist](https://github.com/tjentic/python-standards/blob/583c211b24356017b4750e9fc858f5113a5d4951/plugins/python/skills/conventions/design-checklist/SKILL.md):

| Decision | Answer |
| --- | --- |
| Distribution | The existing `tjentic` distribution |
| Modules | A new package, `tjentic.review`. `github` reads the pull request and posts the comment and status through `gh`. `checkout` handles the fetch, the merge base, the detached worktree and its removal. `selection` produces the selected plugins, conventions and procedure at the head. `findings` holds the schema, the parsed findings, the verdict and the comment's text. `command` holds `add_command` and `run`. Each client gets a `review` module, `tjentic.hosts.claude.review` and `tjentic.hosts.codex.review`, with the two passes. No catch-all module. |
| Public API | `tjentic.review` re-exports `add_command` and `run`. `findings`: `Finding`, `Kind`, `Severity`, `Findings`, `Verdict`, `SCHEMA`. `checkout`: `Candidate`, `checkout`. `github`: `PullRequest`, `read`, `comment`, `set_status`. `selection`: `Standards`, `at_head`. Each client module: `native`, `judge`. Anything else is underscored. `lanes._presets` becomes the public `lane_settings`. The Codex adapter's `_selected_installation` becomes the public `installation`, as Claude's already is. |
| Entry point and I/O | `tjentic.cli.main` reads the arguments and the environment and passes them to `review.run`. `cli._checks_first` includes `review`, because it starts a client. Only `run` reads the clock, for the deadlines. Importing a module does no I/O. |
| Dependency direction | `cli` → `review.command` → `review.github`, `review.checkout`, `review.selection`, `review.findings`, `hosts.<client>.review` → `plugins.*`, `workflows.lanes`, `hosts.host` → `errors`. The client modules depend on `review.findings`, never the reverse. |
| Records and values | Frozen: `PullRequest` (repository, number, base branch, head), `Candidate` (merge base and head, each a 40-character ID, checked when built), `Finding`, `Findings` and `Standards` (plugins with pins, conventions text, procedure). |
| Closed choices | `Kind` (`DEFECT`, `STANDARDS`, `PREFERENCE`; each member knows whether it blocks). `Severity`. `Verdict` (`SUCCESS`, `FAILURE`, `ERROR`; each member carries its status state). |
| Dispatch | A `Reviewer` protocol in `review.command`, with `native` and `judge`, and a table from `Host` to the client module, chosen once in `run`, as `standards._ADAPTERS` does |
| Behaviour owner | `Findings` owns `blocking` and `verdict`. `Candidate` owns `range`. The `gh` and `git` calls are module functions in their adapters. |
| Open modelling choices | None |
| Adapters | `review.github` (`gh`), `review.checkout` (`git`) and the client modules (`claude`, `codex`). Each takes the environment as a mapping. |
| Protocols | `Reviewer`. No inheritance. |
| Exceptions | `ReviewIncompleteError(TjenticError)`, in `review.findings`, is raised by the client modules and `checkout` for every fail-closed case. `run` catches it, sets `error`, then re-raises. `OSError` and `subprocess.TimeoutExpired` are translated with `raise … from`. A refusal before any status is set is a plain `TjenticError`. |
| Absence and failure | A finding's `line` and `convention` may be `None`. Every failure raises. |
| Reporting | `cli.main` already prints `tj: <message>`. `run` returns 0, 1 or 2 as [2.5](#25-the-comment-and-the-status) says. |
| Packages compared | **Checking the JSON:** `jsonschema` 4.x. Not chosen: the client already enforces the schema, and TJ needs typed values anyway, so a parser into the dataclasses that refuses unknown fields does both. **Calling GitHub:** `gh`, as `tracker.py` does. A client library would need a token of its own, and TJ uses your `gh`. |
| Tests | [Section 5](#5-the-tests), in `tests/review/`, mirroring the package. The deadline is passed in. No test reaches the network. |
| Toolchain | No change to the Python version, the dependencies or the gate |

---

## 9. Open questions

- [ ] **1. How does `tj review` choose its review procedure?** (owner: Tommy) TJ must work with no standards, and the procedure must be swappable, so a team can use its own review skill. With none chosen, TJ falls back to the client's built-in reviewer plus the selected conventions.
  - (a) An explicit setting in `.tjentic/config.toml`, such as `review = "dev:review"`, and `documents = "documentation:review"` for documentation-only changes. TJ refuses a procedure whose plugin isn't selected. This is deterministic: the procedure changes only when the committed file does, and a reviewer sees that change. TJ reads it from the base branch, so a pull request can't loosen its own review.
  - (b) Detection: a selected plugin that has a review task becomes the procedure. This can surprise you. Selecting `dev` for its conventions would change how every pull request is reviewed and rated, and a publisher adding a review task to a plugin would change reviews through a pin move, with no change in the repository. Two plugins with review tasks also need a tie-break.
  - *Recommendation:* (a). Each tjentic repository that selects `dev` adds the one line in the rollout's preset step. Until then, the build follows requirement 2 as written.
- [ ] **2. What stops an agent from setting `review` itself?** (owner: Tommy) TJ sets the status with your `gh` login, which every agent's shell also holds. An agent can skip `tj review` and call `gh api …/statuses`.
  - (a) **A GitHub App's check, pinned in the ruleset.** `required_status_checks` takes an `integration_id`, and then only that app's result counts. GitHub's docs require the app to be installed with `statuses:write` and to have "recently submitted a check run", so in practice it is a check run, which only an app can create. It costs nothing. You create the app and install it in the organisation, and TJ keeps its private key. Two limits: it is the bot identity the [vision](../../VISION.md#6-what-tj-never-does) rules out, so it needs your explicit exception; and it holds only while the key is out of reach of the agent's shell. The docs don't say whether the free plan allows pinning a source; that is unverified.
  - (b) **TJ refuses `gh api …/statuses` in the clients it launches**, as it plans for `gh pr merge`. It's only a guardrail: the shell holds your token, so `gh auth token` with `curl`, a differently spelled call or a script gets past it. Claude's rules match command text, and Codex has no such rule.
  - (c) **A record that only TJ's runtime writes**, outside the repository, and checked at merge. The #164 session found on 2 Dec 2026 that a sandboxed command in either client can't connect to a socket under `$XDG_RUNTIME_DIR`, so a sandboxed agent can't forge it. This is where [#164](https://github.com/tjentic/tjentic/issues/164)'s gate is heading for step 3. Its limit: GitHub enforces only what the ruleset sees, so a merge made outside TJ is caught only by a check GitHub can see.
  - *Recommendation:* for now, accept that the gate stops mistakes, not deliberate forgery, and add (b) to the clients TJ launches. Before core step 3, decide between (a), with its exception to the vision, and (c) with merges only through TJ. Only (a) makes GitHub itself refuse a merge "whoever tries it", as requirement 5 asks, and both are only as strong as the sandbox that keeps the key or the socket from the agent's shell.
- [ ] **3. `dev:review` and `dev:review-findings` against the requirements** (owner: Tommy, for dev-standards). `dev:review` still runs the resolver and the native reviewer itself, which [requirement 7](https://github.com/tjentic/tjentic/issues/187) gives to TJ, and pass 2's prompt overrides that. `dev:review-findings` says to "review again only the delta the fixes added", while requirement 1 says a review can't be incremental. *Recommendation:* a dev-standards change: the deterministic steps say "where TJ runs, TJ does this", and the delta rule doesn't apply to TJ's gate.
- [ ] **4. Renovate's other updates** (owner: Tommy). Limiting automerge to the pin group means dependency and lock-file updates wait for someone to run `tj review` and merge them. *Recommendation:* accept that, because they change code that runs.

---

## 10. Status and change log

Status: Proposed, 2 Dec 2026.

<details>
<summary>Change log</summary>

| Date | Change |
| --- | --- |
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
