# Design: TJ passes a pin-only pull request's review by code

| Fact | Value |
| --- | --- |
| Status | Proposed 5 Dec 2026 |
| Level | Full, as the [requirements](requirements.md#6-blast-radius-and-proposed-level) propose |
| Requirements | [requirements.md](requirements.md), Proposed; Tommy accepts both pages together |
| Item | [#376](https://github.com/tjentic/tjentic/issues/376) |
| Follows | The [review gate](../review-gate/design.md)'s fetch (§2.1), comment and status (§2.5); the [Rust-only design](../rust-only/design.md)'s `[review]` table (§2.9) and store |
| Departs from | The review gate's [requirement 5](../review-gate/requirements.md#1-requirements), §2.6, D8 and Tommy's decision 4; for a pin-only pull request, its requirement 2 and §2.3. The core design's [runtime ending](../core.md#starting-and-stopping-the-runtime) and [§3.4](../core.md#34-live-updates-and-pins)'s "one repository to watch". |
| Code read | `main` at `4c53d3d` and `rust-only` at `7655285`, 5 Dec 2026 |

### In 30 seconds

- `tj review` first checks, by code, whether a pull request only moves pins forward. If it does, TJ posts the verdict with no model. Otherwise the normal review runs.
- TJ's runtime watches each repository TJ has worked in, and checks each new head of its open pull requests. A pin pull request gets `review` within about a minute of each push, with no session open.
- Renovate's pin group turns on GitHub's auto-merge, which merges as soon as CI and `review` pass. The Renovate bypass leaves every ruleset.
- TJ's code and the base branch's `[review]` table decide what counts as a pin. The pull request can change neither.
- It ships after the Rust-only switch, and the runtime starts at login.

---

## 1. Boundary

| Inside | Outside | Talks to |
| --- | --- | --- |
| The pin check, run by `tj review` and by the runtime's watcher | What changed in a publisher between two pins | GitHub, through your `gh` |
| The `pin-publishers` setting | Renovate's other pull requests ([#277](https://github.com/tjentic/tjentic/issues/277)) | `git`, for the pull request's commits and each publisher's history |
| The runtime staying up, and starting at login | TJ opening pin pull requests ([#55](https://github.com/tjentic/tjentic/issues/55)) | Renovate's preset, and each repository's ruleset |
| The preset's auto-merge, the rulesets and their check | Who may post `review` ([#192](https://github.com/tjentic/tjentic/issues/192)) | |

---

## 2. Plan

The diagram shows a pin pull request from Renovate's push to the merge.

```mermaid
sequenceDiagram
    participant Ren as Renovate
    participant GH as GitHub
    participant CI as CI
    participant TJ as TJ runtime
    Ren->>GH: push pins, open PR, turn on auto-merge
    GH->>CI: run the required checks
    TJ->>GH: list open PRs (every 60 s, 304 when unchanged)
    TJ->>GH: fetch base and head, and each publisher's history
    TJ->>GH: comment, then review = success
    CI->>GH: checks pass
    GH->>GH: auto-merge merges the head
```

A rebuilt pull request has a new head with no status, so the next round checks it again.

### 2.1 Which pull requests pass

TJ applies the requirements' [table](requirements.md#2-goals), plus one row for the author:

| Row | How TJ tells |
| --- | --- |
| Targets another branch | The base isn't the default branch GitHub reports |
| Comes from a fork | The head's repository isn't the base's. Pushing a branch to the repository needs write access, which Renovate's app has. A fork's pull request gets the normal review. |
| Changes more than pins | Any commit fails [2.2](#22-what-counts-as-a-pin)'s rule |
| Moves a pin backwards | [2.3](#23-forward-on-main-and-agreed) |
| Moves a pin off main | [2.3](#23-forward-on-main-and-agreed); fails |
| Leaves a plugin split | [2.3](#23-forward-on-main-and-agreed); fails |
| Only moves pins forward | Passes |

### 2.2 What counts as a pin

The base branch's `.tjentic/config.toml` names the publishers, beside the other `[review]` keys:

```toml
[review]
pin-publishers = ["tjentic/*", "acme/build-tools"]
```

- Each entry is `owner/repo`, or `owner/*` for every repository of an owner, compared without case. With none, no pull request passes by code.
- The key's final name follows the configuration convention, as the Rust-only design's [R10](../rust-only/design.md#3-decisions) says.

A pin is a full 40-character commit ID in one of these forms, naming a listed publisher:

| Form | Files | The pin |
| --- | --- | --- |
| Plugin manifest | A path ending `.claude-plugin/marketplace.json` or `.agents/plugins/marketplace.json` | A plugin source's `sha`, where its `url` is `https://github.com/<publisher>`, with or without `.git`, or its `repo` is `<publisher>` |
| Action or workflow | `.github/workflows/*.yml` or `.yaml`, and any `action.yml` or `action.yaml` | `uses: <publisher>[/<path>]@<sha>` |
| Tool | The same files | `git+https://github.com/<publisher>[.git]@<sha>` |

Each commit from the base branch's head to the pull request's head must only move pins:

- **A commit with one parent** changes only files of those forms, adding, deleting and renaming none. With every commit ID masked, each file is byte for byte its parent's, and each changed ID is a pin. A manifest's parsed JSON, with its pins put back, also equals its parent's.
- **A merge** counts as no change when one parent is on the base branch and `git merge-tree --write-tree` of its parents gives its own tree.

TJ fetches the base and the head by ID into a new bare repository, as the review gate's [§2.1](../review-gate/design.md#21-the-range-and-the-checkout) does. It reads objects only, with no checkout, so no hook, filter or setting of the pull request's runs.

### 2.3 Forward, on main and agreed

TJ keeps a clone of each publisher in its cache, with no file contents (`--filter=blob:none`). It fetches the publisher's default branch from its canonical address before each check.

- **On main:** the new commit is on the default branch's first-parent line, the commits that were once its tip.
- **Forward:** the old commit is an ancestor of the new.
- **Backward:** the new commit is on main and the move isn't forward. The pull request gets the normal review. A new commit off main fails, naming the pin.
- **Agreed:** at the head, each plugin the pull request moves has one commit in every manifest that lists it. Otherwise it fails, naming the plugin.

TJ checks every move in every commit. The comment lists each pin's move from the base to the head.

### 2.4 The verdict on GitHub

- **Pass or fail:** one comment, then the `review` status on the head, as the review gate's [§2.5](../review-gate/design.md#25-the-comment-and-the-status) posts them. There is no `pending`. The comment lists the pins, says that code checked them with no model, and shows the pull request's text as code.
- **Normal review:** the watcher posts nothing. `tj review` goes on to its passes.
- **A check that can't run**, because GitHub or `git` fails, posts nothing. `tj review` exits 2. The watcher records one report and tries again next round.

`tj review` runs the check after reading the pull request and before choosing a lane. A pin-only pull request never reaches a model, so a model can't overturn its failure.

### 2.5 The watcher

- **Which repositories:** each GitHub repository where a TJ session started or `tj review` ran on this machine, recorded in TJ's store.
- **Each round, every 60 seconds:** TJ lists each repository's open pull requests into its default branch, with the last `ETag`. A 304 costs no rate limit; `gh api` passed one through on 5 Dec 2026.
- **Each new head:** TJ skips a fork's, and one that already has a final `review` status. It reads the head's changed files and checks it only when every path matches a form. It judges each head once.
- **Lifetime:** the runtime stays up while its store records a repository. The installers start `tj runtime` at login, with a systemd user unit on Linux and a `Run` entry on Windows.
- **Updates:** each round, the runtime checks whether its executable was replaced. If so, it starts its successor and retires.

### 2.6 Renovate and the rulesets

- **Merging at once:** the preset's pin group sets `platformAutomerge`, so GitHub's auto-merge merges once every required check passes. Each repository allows auto-merge, as `marketplace` already does.
- **No exemption:** each ruleset loses its Renovate bypass. The "Rulesets hold" check fails on any bypass actor, and stops excusing a merge with no `review`.

---

## 3. Decisions

Each is undecided until Tommy accepts this page.

| # | Question | Chosen | Rejected because |
| --- | --- | --- | --- |
| P1 | Where the check runs | TJ's runtime on your machine | A `pull_request_target` workflow: a status Actions can write, a workflow the pull request changes can write too, and every repository would build TJ. TJ's GitHub App: not built yet; its webhooks can feed the same check later. |
| P2 | Which repositories TJ watches | Those TJ worked in on this machine, from its store | A list in your settings: kept by hand. Every repository your `gh` can see: thousands of requests. |
| P3 | How Renovate merges at once | GitHub's auto-merge, `platformAutomerge` | TJ merging: the requirements forbid it. Renovate's next run: the problem itself. |
| P4 | How publishers are named | `[review] pin-publishers`, at the base | Every publisher a marketplace lists: a repository with no marketplace still pins workflows. One fixed owner: TJ works in any repository. |
| P5 | Telling a pin from other text | Mask commit IDs and compare bytes, and compare a manifest's JSON | A line diff: a changed line can carry more than its pin. Renovate's patterns alone: reformatted JSON could hide a change. |
| P6 | Publisher history | A clone with no file contents, in TJ's cache | GitHub's compare API: it can't see the first-parent line, and costs a request per pin |
| P7 | What "on main" means | The default branch's first-parent line | Any commit the branch reaches: a merged feature branch's commit was never its tip |
| P8 | The author (open question 2) | Only a head in the repository itself, which needs write access | GitHub's permission API per author: unverified for an app's account. Any author: the requirements recommend against it. |
| P9 | The runtime's life (open question 1) | It stays up while it watches, and starts at login | Only while a session is open: a pin waits for someone to start one |
| P10 | When it ships (open question 3) | After the Rust-only switch | Now: built twice, and `main` is frozen |
| P11 | A merge from the base | `merge-tree`'s tree equals the merge's | Any merge with a base parent: a merge can carry its own change |
| P12 | A head already judged | Skip one with a final `review` status | Judge again: every round would post |

---

## 4. What could go wrong

| Risk | What is done |
| --- | --- |
| No machine runs TJ | The pull request waits. The next runtime judges every open head when it starts (P9). |
| Two machines post on one head | Each skips a head with a final status. Two identical comments are accepted. |
| GitHub or `git` fails | No status, one report, a retry each round |
| Load on GitHub | One conditional request per repository a minute, a file list per new head, and a fetch only for a likely pin pull request |
| A publisher's main holds a bad commit | It is pinned unreviewed, a non-goal. The publisher's own gate reviewed it. |
| The bypass goes before the watcher works | [Running it](#6-running-it) removes it last |
| GitHub turns auto-merge off when Renovate rebuilds | Not verified. Renovate's own automerge still merges on its next run, as today. |
| A comment posts but its status doesn't | The next round judges the head again and posts again. Accepted. |
| An agent sets `review` itself | Unchanged, as #192 says |

---

## 5. Tests

| Done when | Case | Tier |
| --- | --- | --- |
| 1 | One case per row of [2.1](#21-which-pull-requests-pass). [marketplace#25](https://github.com/tjentic/marketplace/pull/25)'s diff passes, with both manifests and two workflow forms. | Unit, and integration with local bare repositories for GitHub and publishers |
| 1 | A publisher not listed, a changed `.tjentic/config.toml` and a merge with its own change each get the normal review. A merge from the base passes. | Integration |
| 1 | `tj review` on a pin-only pull request starts no client | Integration, fake `claude` |
| 2 | A branch that adds a file, removes it and moves a pin gets the normal review | Integration |
| 3 | Two heads pushed in turn each get their own status, with no session | Integration, fake `gh`, real runtime |
| 4 | On a disposable repository with the ruleset and auto-merge, a pin pull request merges within 10 minutes of CI passing, with the runtime started at login and no session | Native |
| 5 | The rulesets check fails on any bypass actor; an administrator's run passes on every public tjentic repository | Unit, then the rollout |

---

## 6. Running it

1. Release the check and the watcher. Run `tj review` on a pin pull request: it passes with no model.
2. Each repository using the gate adds `pin-publishers` in an ordinary pull request, whose `tj review` records it for the watcher.
3. Watch the watcher pass the next pin pull request while the bypass still stands.
4. The preset's pin group sets `platformAutomerge`.
5. Remove each bypass and merge the rulesets check's change.
6. Watch the next pin pull request merge with no session open.

Rollback: restore the saved rulesets with their bypass, and revert the preset.

---

## 7. Delivery

| Step | Builds | State |
| --- | --- | --- |
| 1 | These requirements and this design, [#377](https://github.com/tjentic/tjentic/pull/377) | Proposed |
| 2 | The check in `tj review`, with its tests and docs | After the Rust-only switch |
| 3 | The watcher, the store's repositories, the runtime's lifetime and the login start | After step 2 |
| 4 | [Running it](#6-running-it), with notes in the pages this departs from | After step 3 |

---

## 8. Checklist answers

**`rust:design-checklist`**

- **Crates:** the one `tj` package.
- **Modules:** `domain::pins` holds the model; `domain::pins::ports` its ports; `domain::pins::service` the `judge` use case. `worktree` gains `Objects`, fetched commits with no checkout, and `Lineage`, a publisher's history. `github::pulls` lists open pull requests. `marketplace` reads a manifest's pins. `cli::runtime` runs the watcher.
- **Visibility:** `pub` only for `main.rs`, `cli` and the tests, as the Rust-only design has it.
- **Wiring:** `cli::review` builds `Objects` and `Lineage` and calls `judge` before the passes. The runtime builds the watcher with `gh`, the store and the clock.
- **Names:** `Publisher` is a pattern of publisher repositories. A `Move` is one pin's old and new commit. A `Verdict` is `Pass(Vec<Move>)`, `Fail(Failure)` or `NotPinOnly(Reason)`.
- **Values:** `Publisher` parses `owner/repo` or `owner/*`, failing with `PublisherError`. Commits are `forge::Oid`.
- **Entities, aggregates, state:** none. A watched repository is a `forge::Repository` row.
- **Behaviour:** `Publisher::matches`, `Form::pins`, `Verdict::status`. `judge` is a free function: no one type owns it.
- **Events:** none. Results go to GitHub, and failures to reports.
- **Ports:** `Range`, the pull request's commits and files, and `Lineage`, a publisher's history, both `git` at a real boundary. `Forge` is reused. `Pulls` stands for GitHub. None exists only for mocking.
- **Wire and row types:** `github::pulls` owns GitHub's JSON, and `marketplace` the manifest's. No domain type derives serde.
- **Storage:** Diesel. A migration adds `watched_repositories (repository, recorded_at)`. Recording is one insert that ignores a duplicate. If the store is unavailable, the launch warns and goes on.
- **Errors:** `JudgeError` (fetch, `git` or an unreadable object, each with its source), `PublisherError`, and `WatchError` (listing or posting), which becomes a report. `ProceduresError` gains `Publisher`.
- **Panics:** none.
- **Crates:** `regex` 1.13.2 (19 Nov 2026, 26,225 dependents) finds the workflow forms, chosen over hand-written matching; `serde_json` reads manifests.
- **Tests:** as [section 5](#5-tests). Unit tests sit beside the code, and `tests/it` gains a `pins` module.
- **Toolchain:** no change, and no `unsafe`.

---

## 9. Open questions

- [ ] Does GitHub keep auto-merge on when Renovate pushes a rebuilt head? (owner: step 4's rollout)

---

## 10. Status

Proposed 5 Dec 2026. Not verified: GitHub's auto-merge across a rebuild, and `git merge-tree` on Windows. Code read on 5 Dec 2026; the `ETag` call was run that day.

Sources, read 5 Dec 2026: the [requirements](requirements.md), [`VISION.md`](../../VISION.md), [`AGENTS.md`](../../AGENTS.md), the [review gate](../review-gate/design.md), the [Rust-only design](../rust-only/design.md), the [core design](../core.md), `tj/src/cli/review.rs` and `tj/src/domain/review/`, [marketplace#25](https://github.com/tjentic/marketplace/pull/25), `renovate-config`'s `default.json` and `marketplace`'s ruleset.
