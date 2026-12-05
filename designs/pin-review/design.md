# Design: TJ passes a pin-only pull request's review by code

| Fact | Value |
| --- | --- |
| Status | Proposed 5 Dec 2026 |
| Level | Full, as the [requirements](requirements.md#6-blast-radius-and-proposed-level) propose |
| Requirements | [requirements.md](requirements.md), Proposed. Tommy accepts them first. This page is written ahead, and changes if an answer does. |
| Item | [#376](https://github.com/tjentic/tjentic/issues/376) |
| Follows | The [review gate](../review-gate/design.md)'s fetch (§2.1) and its comment and status (§2.5); the [Rust-only design](../rust-only/design.md)'s `[review]` table (§2.9) |
| Departs from | The review gate's [requirement 5](../review-gate/requirements.md#1-requirements), [Renovate exemption and API merge](../review-gate/design.md#26-the-rulesets-and-renovate), [D8](../review-gate/design.md#3-decisions) and [Tommy's decision 4](../review-gate/design.md#9-decided-by-tommy). For a pin-only pull request, its requirements 1 and 2, [checkout of the head](../review-gate/design.md#21-the-range-and-the-checkout), [two passes](../review-gate/design.md#23-selection-conventions-and-the-procedure), `pending` status and [status set with your login](../review-gate/design.md#25-the-comment-and-the-status). For `tj review --pins`, the Rust-only design's [update check](../rust-only/design.md#27-install-and-self-update). |
| Code read | `main` at `4c53d3d` and `rust-only` at `7655285`, 5 Dec 2026 |

### In 30 seconds

- `tj review` first checks, by code, whether a pull request only moves pins forward. If it does, TJ posts the verdict with no model. Otherwise the normal review runs.
- Each repository runs that same check in a GitHub Actions job on every new head. No machine has to be on, and TJ runs nothing in the background.
- Renovate's pin group turns on GitHub's auto-merge, which merges as soon as CI and `review` pass. The Renovate bypass leaves every ruleset.
- What counts as a pin, and the code that checks it, come from the base branch, never the pull request.

---

## 1. Boundary

| Inside | Outside | Talks to |
| --- | --- | --- |
| The pin check in `tj review`, and its `--pins` flag | What changed in a publisher between two pins | GitHub, through `gh` |
| The `pin-publishers` setting | Renovate's other pull requests ([#277](https://github.com/tjentic/tjentic/issues/277)) | `git`, for the pull request's commits and each publisher's history |
| The `pin-review` action, and the workflow that calls it | TJ opening pin pull requests ([#55](https://github.com/tjentic/tjentic/issues/55)) | Renovate's preset, and each repository's ruleset |
| Each repository's Renovate auto-merge, the rulesets and their check | Who may post `review` ([#192](https://github.com/tjentic/tjentic/issues/192)) | |

---

## 2. Plan

### 2.1 Which pull requests pass

TJ applies the requirements' [table of cases](requirements.md#2-goals), first match first, and adds two rows that get the normal review. It tests them before any row that passes or fails:

- **A fork's head.** The head's repository must be the base's, where only an account that can push makes a branch. This answers the requirements' [question about the author](requirements.md#8-open-questions).
- **A pull request that moves no pin**, so an empty commit can't pass by code.

The [pin rule](#22-what-counts-as-a-pin) decides "changes anything besides moving pins". The [history rule](#23-on-main-forward-and-agreed) decides off main, backwards and split.

### 2.2 What counts as a pin

The base branch's `.tjentic/config.toml` names the publishers, beside the other `[review]` keys:

```toml
[review]
pin-publishers = ["tjentic/*", "acme/build-tools"]
```

- Each entry is `owner/repo`, or `owner/*` for every repository of an owner, compared without case. With none, no pull request passes by code.
- An invalid entry is an error naming `review.pin-publishers`, and the gate fails closed. So `tj review` without `--pins` first reads the head's value, and posts a failure for a pull request that makes it invalid. The job doesn't run for that file.
- Its final name follows the Rust-only design's [configuration convention](../rust-only/design.md#3-decisions).

A pin is a full 40-character commit ID in one of these forms, naming a listed publisher:

| Form | Files | The pin |
| --- | --- | --- |
| Plugin manifest | A path ending `.claude-plugin/marketplace.json` or `.agents/plugins/marketplace.json` | A plugin source's `sha`, where its `url` is `<publisher>` or `https://github.com/<publisher>[.git]`, or its `repo` is `<publisher>` |
| Action or workflow | `.github/workflows/*.yml` or `.yaml`, and any `action.yml` or `action.yaml` | `uses: <publisher>[/<path>]@<sha>` |
| Tool | The same files | `git+https://github.com/<publisher>[.git]@<sha>`, or `--git https://github.com/<publisher>[.git]` with `--rev <sha>` on its line |

Each commit the pull request adds to the base branch's tip must only move pins:

- **A commit with one parent** changes only the contents of regular files of those forms, with their modes unchanged. With every commit ID masked, each file is byte for byte its parent's, and each changed ID is a pin.
- **A manifest's** parsed JSON, with its pins put back, also equals its parent's. A comment beside a pin, such as `# v1.2`, must not change.
- **A merge** counts as no change when one parent is on the base branch and `git merge-tree --write-tree` of its parents exits 0 with the merge's own tree.

TJ fetches the base's tip and the head by ID into a new bare repository, from the address the review gate's [range and checkout](../review-gate/design.md#21-the-range-and-the-checkout) uses. It reads objects only, with no checkout, so no hook, filter or setting of the pull request's runs. Every git command that reads or merges objects runs isolated as the review gate's are, with no global, system or environment config, attributes or merge drivers. Fetches keep your settings, such as credential helpers.

### 2.3 On main, forward and agreed

TJ fetches each moved publisher's default branch from GitHub, commits only, into that bare repository. It applies these tests in order, each to every move, as the requirements' table orders them:

| Test | Rule | If any move fails it |
| --- | --- | --- |
| On main | The new commit is on the default branch's first-parent line | Fails, naming the pin |
| Forward | The old commit is an ancestor of the new. An old commit the fetch doesn't hold is not. | Normal review |
| Agreed | In the merge of the base's tip and the head, each plugin the pull request moves, by its entry's `name`, has one commit in the root `.claude-plugin/marketplace.json` and `.agents/plugins/marketplace.json` where both list it | Fails, naming the plugin |

- TJ makes that merge with `git merge-tree`. A conflict there can't be judged, and GitHub can't merge it either, so TJ posts nothing until the branch is updated.
- TJ checks every move in every commit. The comment lists each pin's net move.

### 2.4 The verdict

- **Pass or fail:** one comment, then the `review` status on the head, as the review gate's [comment and status](../review-gate/design.md#25-the-comment-and-the-status) posts them, with no `pending`. The comment lists the pins and says no model checked them.
- **Normal review:** `tj review` runs its passes. With `--pins` it posts nothing and exits 0.
- **A check that can't run**, because GitHub, `git` or a publisher can't be read, posts nothing and exits 2.

`tj review` runs the check before choosing a lane, so a model never overturns a pin verdict. `--pins` needs only `gh` and `git`: no client, store, runtime or update check.

### 2.5 The pin job

Each repository adds one workflow. `pull_request_target` runs it from the default branch, so the pull request can't change it, as [`item.yml`](../../.github/workflows/item.yml) already relies on.

```yaml
name: Pins
on:
  pull_request_target:
    paths: [".github/**", "**/marketplace.json", "**/action.yml", "**/action.yaml"]
permissions:
  contents: read
concurrency:
  group: ${{ github.workflow }}-${{ github.event.pull_request.number }}
  cancel-in-progress: true
jobs:
  pins:
    name: Review a pin-only pull request
    runs-on: ubuntu-latest
    timeout-minutes: 15
    permissions:
      contents: read
      pull-requests: write
      statuses: write
    steps:
      - uses: actions/checkout@<commit> # the default branch
        with:
          persist-credentials: false
      - uses: tjentic/tjentic/.github/actions/pin-review@<commit>
```

- **The checkout is the default branch's**, the trigger's own, never the pull request's. It gives `tj review` its clone, and this repository the action's local path, `./.github/actions/pin-review`.
- **The action** is a composite action in this repository. It builds `tj` with `cargo` from its own commit's files on every run, with no cache. It gives `git` the job's token with `gh auth setup-git`, then runs `tj review <number> --pins`.
- **Its commit is a pin** of `tjentic/tjentic`, which each repository lists in `pin-publishers`. The preset's rule for tjentic actions pinned by a bare commit moves it, and the check passes that move.
- **`paths` only saves builds:** a pull request that touches no file of a pin's form can't be pin-only. `tj` still decides.
- **The job isn't a required check:** only `review` is. A run that fails shows red on the pull request, with TJ's message.

### 2.6 Renovate and the rulesets

- **Merging at once:** once its pin job works, each repository's own Renovate config sets `platformAutomerge` for the pin group, so GitHub's auto-merge merges once every required check passes. Each repository allows auto-merge, and its ruleset requires its CI checks, since auto-merge waits for no other.
- **No exemption:** each ruleset loses its Renovate bypass, which skipped every rule, not only `review`. A repository that requires a linked item gives Renovate's pull requests one: its `renovate.json` sets `prBodyNotes` to `Refs #N`, a standing issue for updates.
- **The check that keeps it:** from step 5, "Rulesets hold" fails on any bypass actor and on a ruleset that requires only `review`, and stops excusing a merge with no `review`. It reads the latest merge by `merged_at`.

---

## 3. Decisions

All are undecided until Tommy accepts.

| # | Question | Chosen | Rejected because | Given up |
| --- | --- | --- | --- | --- |
| P1 | Where the check runs with no session | A job in the repository's Actions | TJ's runtime watching from your machine: it needs polling, a login start, its own updates and a list of repositories, and waits while the machine is off. TJ's GitHub App: not built. | Without Actions, or with a private publisher, only a person's `tj review` passes it. The job's token sets `review`; a workflow on any branch already could ([#192](https://github.com/tjentic/tjentic/issues/192)). |
| P2 | How the job gets `tj` | A composite action that builds its own commit | A release binary: TJ publishes none. A reusable workflow: it can't learn its own commit. | A build of a few minutes on each run, beside CI |
| P3 | How Renovate merges at once | GitHub's auto-merge | TJ merging: the requirements forbid it. Renovate's next run: the problem itself. | Where auto-merge is off, the wait stays |
| P4 | How publishers are named | `[review] pin-publishers`, at the base | A marketplace's list: a repository with none still pins workflows | A line per repository |
| P5 | Telling a pin from other text | Mask commit IDs and compare bytes, and a manifest's JSON | A line diff: a changed line can carry more than its pin | A move that edits its comment gets the normal review |
| P6 | Publisher history, and "on main" | `git`, and the default branch's first-parent line, where Renovate's pins always sit | GitHub's compare API: blind to that line. Any commit the branch reaches: a merged pull request's inner commits were never main. | A rebase merge's inner commits still count. A fetch per publisher per run. |
| P7 | The author | Only a head in the repository itself | GitHub's permission API per author: unverified for an app's account | A fork's pin move gets the normal review |
| P8 | The base moves after a pass | The pass stands, as CI's does | Judging again on each base push: repeated comments, and TJ must tell its own status from a model's. Requiring up-to-date branches: it slows every pull request. | A split that a later base commit makes merges, until the next pin move heals it |
| P9 | A merge from the base | `merge-tree` exits 0 with the merge's tree | Any merge with a base parent: it can carry its own change | A hand-resolved merge gets the normal review |

---

## 4. What could go wrong

| Risk | What is done |
| --- | --- |
| The job can't run, or GitHub is down | No status and a red job. A re-run or `tj review` judges it. |
| The comment posts and the status doesn't | As the review gate does: TJ tries `error`, so auto-merge waits |
| The job runs twice on one head | A second comment and the same status. It posts only what `tj review` would, so no other verdict is lost. |
| Load, and readers of `review` | One job per head that touches a pin's files. No new reader, and the status's format is unchanged. |
| A publisher is removed, or the check rolled back, with a pass open | The pass stands. Close that pull request. |
| A ruleset requires only some CI checks | Auto-merge doesn't wait for the rest. The rulesets check can't tell which jobs matter, so the gap stays with each repository. |
| The bypass goes before the job works, or while another rule still needs it | [Running it](#6-running-it) removes it last, after a Renovate pull request meets every rule |
| A pull request is retargeted to the default branch | It gets its check on the next push or a re-run. The `edited` trigger would post again on every change of its text. |
| Auto-merge is off after a rebuild | Renovate's own automerge still merges on its next run |
| The App later pins `review` | Its design ([#192](https://github.com/tjentic/tjentic/issues/192)) gives the action the App's token |

---

## 5. Tests

| Done when | Case | Tier |
| --- | --- | --- |
| 1 | One case per row of the requirements' table and of [which pull requests pass](#21-which-pull-requests-pass). [marketplace#25](https://github.com/tjentic/marketplace/pull/25)'s diff passes. | Unit, and integration with local bare repositories |
| 1 | A publisher not listed, a changed `.tjentic/config.toml`, a changed mode and a merge with its own change each get the normal review. A merge from the base passes. | Integration |
| 1 | A pin to a fork's commit fails, whatever its ancestry, and so does a pull request that also reverts another pin. A head that makes `pin-publishers` invalid fails. A split that only the base's tip makes fails. A conflict with the base posts nothing and exits 2. | Integration |
| 1 | `tj review` on a pin-only pull request starts no client. `--pins` on any other posts nothing and exits 0. | Integration, fake `gh` and `claude` |
| 2 | A branch that adds a file, removes it and moves a pin gets the normal review | Integration |
| 3 and 4 | On a disposable public repository with the workflow, the ruleset and auto-merge, two heads pushed in turn each get their own status, and the pull request merges within 10 minutes of CI passing, with nobody acting. On a private one, the job posts its status. | Native |
| 5 | The rulesets check fails on any bypass actor and on a ruleset requiring only `review`; an administrator's run passes on every public tjentic repository | Unit, then the rollout |

---

## 6. Running it

Prerequisites: the repository has Actions on, its Actions event policy allows `pull_request_target` for the new workflow, and its ruleset requires its CI checks.

| Step | What |
| --- | --- |
| 1 | Release the check and the action. The rulesets check accepts the Renovate bypass or none until step 5. |
| 2 | Each repository that uses the gate and pins a publisher adds `pin-publishers`, with `tjentic/tjentic` in it, and the workflow in one ordinary pull request, and allows auto-merge. One that requires a linked item also sets `prBodyNotes`. |
| 3 | Once a repository's pin job has set `review` on a pin pull request, that repository's Renovate config sets `platformAutomerge` for the pin group |
| 4 | Remove a repository's bypass once a pin pull request there has `review` set by the pin job and meets every other rule without the bypass: each required check green and no approval needed. A repository that pins no publisher shows the other rules with any Renovate pull request. Where the job can't work, that repository keeps its bypass and step 5 waits for it. The rulesets script saves the ruleset under a dated name first, apart from the first rollout's saves. |
| 5 | Once each repository's latest merge carries `review`, the rulesets check refuses any bypass |

Rollback: the script restores step 4's named save; each repository's `pin-publishers` and `platformAutomerge` are removed and auto-merge turned off on its open pin pull requests; the rulesets check and each workflow are reverted. A pass already posted stands.

---

## 7. Delivery

| Step | Builds, with its [tests](#5-tests) | State |
| --- | --- | --- |
| 1 | These requirements and this design, [#377](https://github.com/tjentic/tjentic/pull/377) | Proposed |
| 2 | The check in `tj review`, `--pins` and their docs; done when 1 and 2 | After the Rust-only switch, so it isn't built twice while `main` is frozen |
| 3 | The action and this repository's workflow; done when 3 and 4 | After step 2 |
| 4 | The rulesets script and check, [running it](#6-running-it), and notes in each page this departs from; done when 5 | After step 3 |

---

## 8. Checklist answers

**`rust:design-checklist`**

- **Crates:** the one `tj` package.
- **Modules:** `domain::pins` holds the model, `domain::pins::ports` its ports and `domain::pins::service` the `judge` use case. `worktree` gains `Objects`, fetched commits with no checkout. `marketplace` reads a manifest's pins, and `project::review` reads `pin-publishers`.
- **Visibility:** `pub` only for `main.rs`, `cli` and the tests.
- **Wiring:** `cli::review` builds `Objects` and calls `judge` before the passes, or alone with `--pins`.
- **Names and values:** `Publisher`, a pattern of publisher repositories, parses `owner/repo` or `owner/*` or fails with `PublisherError`. A `Move` is one pin's old and new `forge::Oid`. A `Verdict` is `Pass(Vec<Move>)`, `Fail(Failure)` or `NotPinOnly(Reason)`.
- **Entities, aggregates, state, events, storage, panics:** none.
- **Behaviour:** `Publisher::matches`, `Form::pins`, `Verdict::status`. `judge` is a free function: no one type owns it.
- **Ports:** `Range`, the pull request's commits and files, and `Lineage`, a publisher's history. Both stand for `git`, and `Objects` implements both. The review's `Forge` is reused. None exists only for mocking.
- **Wire and row types:** `marketplace` owns the manifest's JSON. No domain type derives serde.
- **Errors:** `JudgeError` (a fetch, `git`, an unreadable object or a conflict with the base, each with its source) and `PublisherError`. `ProceduresError` gains `Publisher`, naming the file and key.
- **Crates compared:** `regex` 1.13.2 (released 19 Nov 2026, last commit 18 Nov 2026, 26,225 dependents) finds the workflow forms. A YAML parser can't: a tool's pin sits inside a `run:` script's text. `serde_json`, already used, reads manifests.
- **Tests:** as [the tests](#5-tests). Unit tests sit beside the code, and `tests/it` gains a `pins` module.
- **Toolchain:** no change, and no `unsafe`.

**`python:design-checklist`:** doesn't apply: the change adds no Python.

---

## 9. Open questions

- [ ] Does GitHub keep auto-merge on when Renovate pushes a rebuilt head? (owner: Tommy, at the rollout)

---

## 10. Status and change log

Proposed 5 Dec 2026. Not verified: GitHub's auto-merge across a rebuild, `prBodyNotes` satisfying the linked-item check, `git merge-tree` on Windows, the build's time on a runner, and a composite action building from its own commit's files.

<details>
<summary>Change log</summary>

| Date | Change |
| --- | --- |
| 5 Dec 2026 | The check with no session moved from a watcher in TJ's runtime to an Actions job. Four reviews kept finding faults in the watcher. |

</details>

Sources, read 5 Dec 2026: the pages linked above, `tj/src/cli/review.rs`, `tj/src/domain/review/`, `.github/workflows/item.yml`, [marketplace#25](https://github.com/tjentic/marketplace/pull/25), `renovate-config`'s `default.json`, and this repository's and `marketplace`'s rulesets.
