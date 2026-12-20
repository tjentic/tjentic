# Design: what comes first

| Fact | Value |
| --- | --- |
| Status | Proposed, 19 Dec 2026; revised 20 Dec 2026 for Tommy's decisions that day: priorities P1 to P3, and an item's design |
| Level | Full ([requirements](requirements.md#6-blast-radius-and-level)) |
| Requirements | [What comes first](requirements.md), accepted by Tommy on 19 Dec 2026 with his additions of 19 and 20 Dec. This page links them and doesn't repeat them. |
| Item | [#602](https://github.com/tjentic/tjentic/issues/602) |
| Scope | The crate `tj`: tracker items, `tj handoff`, session start, `tj review`'s filing and pass 2, the store; each repository's `.tjentic/config.toml` and `.tjentic/tracker.toml` |
| Code read | `docs/602-priority` at `bedadf24` (`main` at `244d6464`), 19 Dec 2026 |

### In 30 seconds

- **One item type.** A tracker item is an `Item` whose state is not yet sent, open or closed. `Item::new` takes only checked values, so an item without its shape can't be built. `submit` creates it once, as today's requests do.
- **The tracker's own features hold the shape.** GitHub: the issue type, the Priority issue field with the options P1, P2 and P3, labels `affects:PART`, `needs:PART` and `broken`, and a Markdown body with fixed sections. Azure Boards: the work item type, its Priority field (1 to 3), tags and a Markdown description. Agents search with the tracker's own search.
- **Parts live in `.tjentic/config.toml`:** `[parts]` lists them, `needs` names what every change needs, `[upstream]` names other repositories. TJ reads them at the default branch.
- **`tj handoff` is the gate.** It refuses work that needs a part an open, higher-priority item marks broken, naming that item. A person allows one start with `tj priority allow` in their own terminal. Sessions show what is broken first, and an unreachable tracker only warns.
- **The design comes with the item.** An item's `## Design` names a file on the default branch. A handoff puts its text in the recipient's instructions, and `tj review`'s second pass checks the change against it.
- **Limits, stated plainly.** TJ checks only the starts it makes: work typed into a running session is not checked ([open question 1](#10-open-questions)). On one account, "only a person" stops an agent's mistake, not a deliberate forgery ([3.6](#36-allowing-one-start)). A native subagent gets no design until TJ starts subagents itself, and TJ can't tell an accepted design from any other file ([3.12](#312-the-items-design)).

---

## 1. How a start is checked

```mermaid
sequenceDiagram
    participant A as Agent or you
    participant H as tj handoff
    participant S as Settings at the default branch
    participant T as Trackers (here and upstream)
    participant D as TJ's store
    A->>H: tj handoff '#546' --next ... --lane L4 --reason ...
    H->>S: parts, needs, upstream
    H->>T: read #546, then the open items marked broken
    T-->>H: #546 P2 needs items; #374 P1 broken, affects review
    H->>D: an allowance a person gave for this start?
    alt a broken item blocks and nobody allowed it
        H->>D: record the refusal
        H-->>A: refused, naming #374 and tj priority allow ID
    else nothing blocks, or the allowance is used now
        H->>D: record the offer, and use the allowance in the same transaction
        H-->>A: the recipient's tab opens
    end
```

A worked example, in a repository whose `.tjentic/config.toml` says every change needs `review`:

1. **An agent files the fault.** `create_item` with kind `bug`, priority `P1`, affects `review`, broken, needs `ci`, a problem and two "done when" lines.
   - GitHub gets issue #374: type Bug, Priority P1, labels `broken`, `affects:review`, `needs:ci`.
2. **Another agent hands off #546** (P2, needs `items`).
   - Every change here needs `review`, and #374 ranks higher and marks `review` broken, so TJ refuses: "TJ won't start #546 (P2): it needs review, which #374 (P1) says is broken."
   - `tj handoff '#374' --next …` starts as usual: it is the broken item.
3. **Tommy allows the one start.** In his own terminal he runs `tj priority allow 3f2a9c1e`, sees the refusal, and types `374` to confirm.
   - The agent repeats the handoff, and it goes ahead. TJ records "allowed by tommy@arch, 14:02, used by transfer 9b1…".
   - Handing off #551 next is refused again.
4. **#374 merges and closes.** Nothing is refused, and new sessions no longer list it.
5. **#602's design is accepted and merged.** An agent runs `tj item specify '#602' --design designs/priority/design.md`. The next `tj handoff '#602' --next "Build step 1"` opens a session whose instructions hold that file's text, and `tj review` of step 1's pull request checks the code against it.

---

## 2. The boundary

| Inside | Outside | Talks to |
| --- | --- | --- |
| The `Item` type and its shape, `tj item create`, `specify` and `show`, the `create_item` tool | Estimates, scheduling, guessing a part from code ([non-goals](requirements.md#3-non-goals)) | GitHub through your `gh`: issues, labels, issue types, issue fields, another repository's committed files |
| The parts, `needs` and `[upstream]` settings | Gating work that a session starts without TJ seeing it ([open question 1](#10-open-questions)) | Azure Boards' REST API, as `tj item create` does |
| The gate in `tj handoff`, `tj priority` and `tj priority allow` | Stopping an agent that edits the tracker or TJ's store, or rebuilds `tj` ([3.6](#36-allowing-one-start)) | TJ's store |
| What a session is told at start, `tj review`'s filed findings, and the item's design in a handoff and in review | Whether an item needs a design, and how one is written or accepted ([vision §5](../../VISION.md#5-how-work-happens)); native "blocked by" links and GitHub Projects | The process table, to tell a person's terminal from a session; the repository's default branch, for the design |

---

## 3. The plan

### 3.1 The item

There is one `Item` type in `domain::item`. A draft is an item not yet sent. Every value it holds is a checked type, parsed at the command's and the tool's edge, so the shape can't be missing:

| Part | Type | Rule |
| --- | --- | --- |
| Title | `Title` (exists) | One line of visible text |
| Kind | `Kind`: `Bug`, `Task`, `Feature` | GitHub's default issue types, for both organisations and personal accounts (read 19 Dec 2026) |
| Priority | `priority::Priority`: `P1` > `P2` > `P3` | Only those names, Tommy's decision of 20 Dec 2026; [3.2](#32-where-each-tracker-keeps-the-shape) maps them to each tracker |
| Affects | `part::Affects` | One or more of this repository's parts, and whether the item says they are **broken** now |
| Needs | `part::Needs` | Parts here or `ALIAS:PART` upstream; may be empty, but is always stated |
| Description | `Description`: `Problem`, `DoneWhen`, optional `Design`, optional `Details` | A problem with visible text; one or more "done when" lines, each one line; the design as [3.12](#312-the-items-design) says |
| State | `State`: `Unsent`, `Open(Created)`, `Closed(Created)` | `Created` (exists) is the reference and URL |

What each priority means, from the [requirements](requirements.md#7-open-questions):

| Priority | Means |
| --- | --- |
| P1 | Do it now: it stops other work or harms its users, and comes before everything else |
| P2 | Do it next: it matters, but nothing is stopped while it waits |
| P3 | Do it when nothing above it is waiting |

- **`Item::new`** takes those values and returns an `Unsent` item. It reads nothing and can't fail: each rule is in its value's constructor.
- **`Item::submit(self, requests, tracker, placement, request_id, clock)`** is today's `service::create`, moved onto the item. It records the request before the tracker is contacted and returns the item `Open`.
- **`Placement`** holds what creating needs besides the item: the destination's declared `fields` and the parent. A read item has none, so they stay off `Item`.
- **The request's identity** is derived as now, from the destination, every part of the item and the placement. The same command repeats the same request.
- **At the edge.** `create_item` requires `kind`, `priority` (`P1`, `P2` or `P3`, listed in its schema), `affects`, `needs` (an empty list allowed), `problem` and `done_when`; `broken`, `design` and `details` are optional. Its schema lists the repository's parts with their descriptions.
- **`tj item create`** takes the same as flags, with `--needs none` for no part. It refuses `--description`, naming `--problem`, `--done-when` and `--details`. A priority given as a word, such as `urgent`, is refused, naming P1, P2 and P3.
- **`tj item specify REF`** gives an existing item its shape. An unspecified item needs every part, as `create` does. A specified one changes only the parts given, so `--design PATH` or `--priority P1` alone is enough.

The recovery steps keep their shape. `Step::Link` becomes `Step::Finish`, which every request now passes:

- It reads the new item back and adds any part of the shape the tracker dropped. GitHub silently drops a type, label or field value it won't set.
- Then it links the parent, if there is one. A failure leaves the request `Created` with the reason, and repeating the command retries only this step.

**Requests an earlier build recorded.** Their stored drafts have no shape, so no `Item` can be rebuilt from them, and nothing converts them:

- the new columns change the store's baseline, so the first run resets the store and keeps the old one as a copy, as TJ does for every baseline;
- an unresolved request is resolved with the earlier build before installing, or checked in the tracker by hand ([running it](#7-running-it));
- a repeated old command is a new request, with a new identity, and needs the shape like any other.

`domain::item::handoff::Item`, the local record of who owns a piece of work, is renamed `handoff::Work`. It names a task, or a tracker item by its name, and the store table keeps its name.

### 3.2 Where each tracker keeps the shape

| Part | GitHub | Azure Boards |
| --- | --- | --- |
| Kind | The issue type of that name, sent as `type` on create | The work item type `[trackers.NAME.kinds]` maps it to |
| Priority | The owner's single-select issue field named Priority, with options named `P1`, `P2` and `P3`, sent as `issue_field_values` | `Microsoft.VSTS.Common.Priority`: P1 is 1, P2 is 2, P3 is 3 |
| Priority, `priority = "labels"` | Label `P1`, `P2` or `P3` | Tag `P1`, `P2` or `P3` |
| Affects, needs | Labels `affects:PART`, `needs:PART`, `needs:ALIAS:PART` | Tags of the same names |
| Broken | Label `broken` | Tag `broken` |
| Description | Markdown body: `## Problem`, `## Done when` as a list, `## Design`, `## Details` | `System.Description` stored as Markdown (`/multilineFieldsFormat/System.Description`), the same sections |

```markdown
## Problem

Each re-review reads the whole pull request again, so rounds never settle.

## Done when

- A re-review reads only what changed since the last one.
- Review rounds stop at a cap.

## Design

`designs/review-rounds/design.md`
```

- **Priority names.** TJ writes and reads only `P1`, `P2` and `P3`. A field option, label or Azure value outside them, such as Azure's 4 or a field still named "Urgent", reads as unspecified, naming the value ([3.10](#310-items-without-the-shape)). TJ never renames an owner's field.
- **The tracker's own setting.** `.tjentic/tracker.toml` gains `priority = "field"`, the default, or `"labels"`, per tracker. "labels" serves an owner without a Priority field.
- **Azure's kinds.** An Azure tracker gains `[trackers.NAME.kinds]` with `bug`, `task` and `feature`, each a work item type. Process templates name their types differently, so the table replaces `work_item_type`, which TJ refuses, naming the table.
- **The checks before anything is recorded,** in the adapter's `check`:
  - On GitHub, push access to the repository: without it GitHub drops a type, labels and fields. Then the kind among the repository's issue types, and with `"field"` the owner's Priority field with the options `P1`, `P2` and `P3`. A field without them is refused, saying an owner renames its options or the tracker sets `priority = "labels"`.
  - A personal account's fields need `gh auth refresh -s read:user`, which the refusal says, or `priority = "labels"`.
- **Labels.** The GitHub adapter makes any label the repository lacks before it creates the issue, so it never depends on GitHub creating labels on first use.

What an agent runs to find items, which TJ also gives each session (3.7):

| To find | GitHub | Azure Boards (WIQL) |
| --- | --- | --- |
| What is broken | `gh issue list -R O/R --label broken` | `[System.Tags] CONTAINS 'broken'` |
| What affects or needs a part | `--label affects:review`, `--label needs:review` | `[System.Tags] CONTAINS 'needs:review'` |
| By kind and priority | `gh search issues --repo O/R -- 'type:Bug field.priority:P1'`, or `label:P1` | `[System.WorkItemType] = 'Bug' AND [Microsoft.VSTS.Common.Priority] = 1` |
| What follows a design | `gh search issues --repo O/R -- '"designs/priority/design.md" in:body'` | `[System.Description] CONTAINS 'designs/priority/design.md'` |
| One item's shape | `tj item show '#374'` | `tj item show 42` |

On 19 Dec 2026 `type:Bug` found two issues in `tjentic`, and `field.priority:Urgent` filtered to none rather than being ignored. On 20 Dec 2026 no `tjentic` issue had any Priority value, so renaming the options loses nothing.

### 3.3 Parts

```toml
# .tjentic/config.toml
needs = ["review", "ci", "tj:review"]   # what every change here needs

[parts]                                  # this repository's parts, each with what it covers
review = "tj review: its passes, comment and required status"
ci = "The CI jobs the ruleset requires"
items = "Creating and reading tracker items"

[upstream]                               # other repositories, by the name parts here use
tj = "tjentic/tjentic"
```

- **Names.** A part is lowercase letters, digits and `-`, at most 30 characters, and not `none`. An alias is the same, at most 12, so `needs:ALIAS:PART` fits GitHub's 50-character label.
- **Each description** is one line of visible text, which `create_item` shows the agent.
- **What is checked.** TJ refuses an unlisted part and an unknown alias. It also refuses an alias naming this repository, and a `needs` entry the parts don't list.
- **Where they are read.** At the default branch, as the plugin selection reads it, so a branch can't loosen its own gate. A part a pull request adds can be used once it merges.
- **No parts listed.** `tj item create` is refused, saying to add `[parts]`; requirement 1 allows no item without affects. The gate then has nothing to check.

### 3.4 The rule

Work is what a start is for: a tracker item, or a task with none. Its **rank** is the item's priority, or below `P3` for a task or an item without the shape. Its needs are the item's needs plus the repository's `needs`.

An open item **blocks** the work when all of these hold:

- it is specified and marked broken, in this repository's tracker or an upstream's;
- it ranks strictly higher than the work;
- a part it affects is one the work needs, an upstream's part counting as `ALIAS:PART` here;
- it is not the work's own item.

The rule reads only what items state ([goal 3](requirements.md#2-goals)). Only a strictly higher priority blocks, so of two broken items that need each other's parts the higher one starts, and equal ones both do: they can't deadlock. One broken item marks every part it affects broken; a fault in one part goes in its own item.

### 3.5 Every path that starts or takes work

| Path | What it does | Checked | Why |
| --- | --- | --- | --- |
| `tj handoff TASK` | Starts a task in a new tab | Yes: the repository's needs, ranked lowest | A task with no item still needs what every change needs |
| `tj handoff ITEM --next` | A new session takes an item nobody owns | Yes | The item's needs and the repository's |
| `tj handoff … --to THREAD` | An existing session takes it | Yes | As above |
| `tj handoff --retry` | Reopens an offer | No | The offer was checked when made; cancel and offer again to recheck |
| The recipient's `tj claude` or `tj codex --handoff` | Takes the offered item | No | Admitted at the offer |
| `tj claude`, `tj codex`, `tj recover` | Opens a session that names no work | No: shows what is broken | TJ can't tell what the session will do ([open question 1](#10-open-questions)) |
| `watch_pull_request`, `tj register` | Records the finished work's pull request | No | The work is done; refusing would lose the closeout, not the work |
| `tj item create`, `create_item`, `tj sessions link` | Creates or links | No | Nothing starts |

- **The check runs before the offer is recorded,** so a refused handoff records no offer and opens no tab.
- **The handoff's item.** It is the ITEM argument when it reads as a reference in the selected tracker (`#546`, a URL, `provider:scope:id`). Any other text is a task.

### 3.6 Allowing one start

A refusal is recorded in TJ's store with an ID and what it was refused against: the worktree, the work, and the blocking items.

```text
tj: TJ won't start #546 (P2): it needs review, which #374 (P1) says is broken.
Work on #374 starts as usual. To allow this one start, a person runs
`tj priority allow 3f2a9c1e` in their own terminal, outside any session.
```

`tj priority allow [ID]` takes the refusal's ID, or a unique prefix of at least 8 characters, or asks which with none. It refuses:

- **inside a session,** by the client's markers, as `tj handoff` reads them today (`CLAUDE_CODE_SESSION_ID`, `CLAUDECODE`, `CODEX_THREAD_ID`);
- **under one,** when a parent process is the `tj` of an open launch, matched by the process ID and start time the store records, as `runs_under` does for a recipient's claim. This catches `env -u CLAUDECODE tj …`;
- **without a terminal:** standard input and error must be a terminal. It shows the refusal and asks for the blocking item's number; `yes | tj …` or an agent's tool gets no prompt.

It then records who allowed it: the operating system account and host, from `sysinfo`, and the time. The next handoff of the same work in the same worktree uses the allowance in the same transaction that records its offer. It counts only while no other item blocks. Each later start is refused again.

**What this can't do.** Agents run as your account, so an agent that means to can escape the checks:

- it can detach from the session (`setsid`), fake a terminal (`script`), write TJ's store, rebuild `tj`, or edit the tracker with your `gh`;
- TJ stops an agent that tries `tj priority allow` from its session, which is the mistake it can see;
- the forgery needs a channel the agent's shell can't reach: TJ's own view taking your keystrokes ([core step 9](../core.md#33-claude-driver)), or TJ's GitHub App, whose key agents never hold ([#192](https://github.com/tjentic/tjentic/issues/192)).

The [plan](../../plans/migration/PLAN.md) records the gap beside the review status's, as [open question 3](#10-open-questions) asks.

### 3.7 What a session and `tj priority` show

When `tj claude`, `tj codex` or `tj recover` opens a session, a handoff's recipient too, TJ reads what is broken before the client starts:

- it prints it to the terminal, and adds it to TJ's instructions: Claude's instructions file and Codex's developer instructions, which reach the model before the first prompt;
- the instructions add the searches in [3.2](#32-where-each-tracker-keeps-the-shape) and that TJ refuses the starts in 3.5;
- a repository with no parts and no upstream reads nothing, so it costs nothing.

`tj priority` prints the same, with what TJ couldn't check and the refusals waiting for a person:

```text
Broken
  #374     P1  affects review  Re-reviews never settle
           Every change here needs review: all work below P1 waits, except on #374.
  tj:#612  P2  affects pins    Pins stop moving
           Waiting: #551 (P3)
Marked broken, but unspecified
  #380     missing: priority, done when
Couldn't check
  tjentic/marketplace: GitHub couldn't be reached
Waiting for a person
  3f2a9c1e  #546, past #374, refused 14:02
```

What waits on a part is every start, when the repository's `needs` names it. Otherwise it is each open, lower-ranked item that needs it, at most ten a part. The session's text is cut the same way, since Codex's instructions must fit its command line.

### 3.8 Other repositories

- **The settings.** For each `[upstream]` entry, TJ reads that repository's `.tjentic/config.toml` and `.tjentic/tracker.toml` at its default branch, through `gh api repos/O/R/contents/PATH`, and reads its tracker for reading.
- **The checks.** An `ALIAS:PART` must be one of the upstream's parts. Its broken items block work here that needs `ALIAS:PART`, as in 3.4.
- **Direct only.** A repository's upstreams are the ones it names, so a chain or a loop of names reads each repository once.
- **GitHub only.** An upstream is a GitHub repository, since TJ reads its settings through GitHub. Its tracker may be either kind.

### 3.9 When a tracker can't be reached

Every read the gate makes can fail: the work's item, the broken items here or upstream, or an upstream's settings. Each failure becomes one line, and the start goes ahead:

```text
tj: couldn't check priority in tjentic/marketplace: GitHub couldn't be reached. The start goes ahead.
```

TJ refuses only on what it read. A repository's own settings that don't parse refuse the start with the error, as `tj review` does: they are a local mistake, not an unreachable tracker. A tracker selected only with `create = "deny"` is still read: the gate selects for reading.

### 3.10 Items without the shape

`Tracker::read` returns `Found::Specified(Item)` or `Found::Unspecified`: the reference, whether it is open, its raw title and what is missing or invalid. That includes a part the catalog doesn't list. It is never an error.

- **They block nothing,** even when labelled `broken`: an unspecified item has no priority that could rank higher. `tj priority` lists such broken items so a person can fix them.
- **As work they rank lowest** and need only what every change needs.
- **`tj item specify REF`** takes the same arguments as `create` and writes the shape onto an existing item, keeping its old text under Details. That is how #374 and the other open items get theirs.

### 3.11 `tj review`'s filed findings

`tj review` files findings outside a change through the same `Item::submit`, so each needs the shape:

- **Kind:** `Bug` for a defect, `Task` otherwise. **Priority:** `P2` for a finding of severity `MEDIUM`, `P3` for `LOW`; only those are filed, since serious findings block.
- **Affects:** the part the reviewer names, a new required `part` in pass 2's schema, listing the base branch's parts. Not broken. **Needs:** none.
- **Description:** the summary and consequence as the problem; "A review no longer reports this at FILE" as done when; today's text, marker included, as Details.
- **Without parts.** A base branch that lists no parts files nothing, and the comment says so, as [review-gate D19](../review-gate/design.md#3-decisions) does for any filing failure.

### 3.12 The item's design

An item's `Design` is the path of one file in its repository, such as `designs/priority/design.md`. TJ doesn't know what a design is: it carries the file the item names. Whether an item needs one, and how it is written and accepted, stays the selected standards' business ([vision §5](../../VISION.md#5-how-work-happens)).

- **Recording it.** `tj item create --design PATH`, `create_item`'s `design`, or later `tj item specify REF --design PATH`, usually once the design's pull request merges. `--design none` removes it.
- **What is checked.** The path is relative, has no `..`, and names a file at the default branch, read as the settings are. So a design still in a pull request can't be recorded.
- **"Accepted".** TJ can't see a person accept a design, since it holds no design stage: the default branch stands in. Here a design merges only after Tommy's yes, which TJ doesn't check. [Open question 4](#10-open-questions) asks whether only a person may record one.

**In a handoff.** At the offer, after the gate, TJ reads the design at the default branch and keeps its path and text with the offer. The recipient's launch adds the text to TJ's instructions, after the selected standards, headed "The design for #602, designs/priority/design.md":

- **Claude** gets it in the instructions file, `--append-system-prompt-file`, so its length is no problem.
- **Codex** gets it in its developer instructions. They ride its command line until core [step 3](../core.md#63-step-3-codex-driver-and-relay)'s relay passes them on `thread/start`. Until then, a design too long for the line (32,766 characters on Windows, 128 KiB an argument on Linux) refuses the offer, saying to hand the item to Claude. This repository's designs run from 10 to 250 KB, so on Windows only the smallest would fit. The plan records the gap.
- **A missing design.** A recorded path that is missing at the default branch refuses the offer, naming it; `tj item specify` fixes the record. An item that can't be read starts with [3.9](#39-when-a-tracker-cant-be-reached)'s warning, without its design.
- **A reopened session** that holds the item, through `tj claude`, `tj codex` or `tj recover`, gets the kept path read again at the default branch.

**In delegation.** When TJ starts a subagent itself, through its `delegate` tool, the subagent's instructions carry the design of the item the delegating session holds. Native subagents, Claude's `Agent` and Codex's `spawn_agent`, start without it until `delegate` replaces them: core [step 5](../core.md#65-step-5-delegation-on-codex-and-tj-open) for Codex and [step 7](../core.md#67-step-7-claudes-own-screen-claude-delegation-and-the-acp-subagent-view) for Claude. The plan adds the case to each step.

**In review.** `tj review`'s second pass checks the change against the design of each item the pull request is for:

- **The items.** The issues the pull request closes, as GitHub lists them (`closingIssuesReferences`), and any item TJ's store records a `watch_pull_request` or `tj register` wait for on it.
- **At the base.** Each design is read at the review's base, as the review's settings are, so a pull request can't change what it is checked against. An edit to the design is reviewed as part of the diff.
- **The brief and the schema.** Pass 2's brief, on standard input, gains each design's text. Its schema gains the finding kind `design`: where the change departs from the design, naming the design's section. Severity follows the review's own rules, so a serious departure blocks.
- **Gaps.** A design missing at the base, or an item that can't be read, ends the review in `error`, as an unread file does. A pull request whose items record no design is reviewed as today, and the comment says no design was checked.

**What TJ can't enforce here:**

- that a design was accepted, beyond its being on the default branch;
- that an item which needs a design records one;
- the design reaching a native subagent before core steps 5 and 7, or work typed into a plain session ([open question 1](#10-open-questions));
- a Codex handoff of a long design before the relay: it is refused rather than sent without the design;
- that the agent follows it: TJ puts it in front of the agent, and the review reports departures.

---

## 4. Decisions

| # | Question | Chosen | Rejected because |
| --- | --- | --- | --- |
| D1 | Where the shape lives | The tracker's own type, priority field, labels or tags, and description | TJ's store: other machines wouldn't see it ([constraints](requirements.md#4-constraints)). Text conventions in the body: not searchable as a filter. |
| D2 | GitHub priority | The owner's Priority issue field; labels by setting | Labels only: the field is GitHub's own priority, shown and sorted in issues and projects. The field only: an owner without one couldn't use TJ. Detecting which: each read could then disagree with the last. |
| D3 | Parts on GitHub | Labels | Multi-select issue fields: they belong to the owner, but parts belong to each repository. |
| D4 | How an item says "broken" | One `broken` mark for the item | A mark per part: two labels for every part, and the requirements speak of the item, "unmarks it". |
| D5 | Kind in the shape | Yes: Bug, Task, Feature, as native types | Leaving it out: it is the category both trackers already search by, and Tommy's question asked for one. |
| D6 | The domain type | One `Item` with a lifecycle `State` | `Draft` beside a read type: Tommy's decision, 19 Dec 2026, so no part is declared twice. |
| D7 | Where the gate runs | `tj handoff`, before the offer is recorded | The recipient's launch: its refusal would show in a tab the agent can't see. |
| D8 | How a person is told from an agent | Markers, parent processes and a terminal prompt | A desktop dialog: none over SSH, and the store is still writable. A PIN: its hash is in a file the agent can overwrite. Claude's `--disallowedTools`: Claude only, and `env tj` passes it. |
| D9 | Where an allowance is recorded | TJ's store, shown by `tj priority` | A tracker comment: agents write with the same login, so it proves nothing more. |
| D10 | Upstream reach | Direct upstreams only | Following chains: a repository would be stopped by one it never named. |
| D11 | Unreachable trackers | Start and warn, per source | Tommy's decision ([requirements](requirements.md#7-open-questions)) |
| D12 | Description format | Markdown in both trackers, read with `pulldown-cmark` | Azure's HTML: its editor rewrites markup, so reading it back is guesswork. |
| D13 | Priority names | `P1` to `P3` only; an owner renames its field's options to match | Mapping the field's own words, such as "Urgent", to P names: one priority would have two names, which Tommy ruled out on 20 Dec 2026. |
| D14 | How an item records its design | A `## Design` section holding a path | An issue field: the owner's, so a personal account or another owner lacks it. Finding the design by the item its page names: that is a standard's page layout, which TJ never relies on ([vision §6](../../VISION.md#6-what-tj-never-does)). A link pinned to a commit: an accepted change to the design wouldn't reach the work. |
| D15 | How a recipient gets the design | Its text in TJ's instructions | The path in the assignment: the agent would have to choose to read it. The text in the first prompt: the prompt rides both clients' command lines. |
| D16 | Which copy review checks against | The base's | The head's: a pull request could loosen what it is checked against. |

---

## 5. What could go wrong

| Risk | What is done about it |
| --- | --- |
| An agent forges an allowance, or unmarks or lowers an item with `gh` | Accepted until TJ's view or App (3.6); the plan records it. The gate stops mistakes. |
| One broad broken item stops too much | Priority limits it to lower-ranked work, and a fault per part goes in its own item. A person allows a start or unmarks the item. |
| A repository lists no parts and can't create items | The refusal says to add `[parts]`. [Running it](#7-running-it) adds them where TJ files items. |
| GitHub drops a value TJ sent | `check` refuses without push access or the field. `Finish` reads the item back and adds what is missing, or keeps the request open to retry. |
| An Azure DevOps Server can't store Markdown | Azure refuses the item, so nothing half-specified is created. The plan records the gap. |
| The Priority field is hidden from some readers (`tjentic`'s is "organization members only") | Their items read unspecified and block nothing. Accepted: Tommy reads as a member. |
| Every handoff reads the tracker | Two or three reads, under the stop flag. A repository with no parts and no upstream reads nothing. |
| Work starts in a plain session, unchecked | The session shows what is broken first ([open question 1](#10-open-questions)). |
| An old request is lost in the store reset | [Running it](#7-running-it) resolves pending requests first; the copy stays. |
| An owner's Priority field still has words, as `tjentic`'s does | `check` refuses item creation until its options are `P1`, `P2` and `P3`, and existing values read unspecified. [Running it](#7-running-it) renames `tjentic`'s first. |
| A large design fills the recipient's context | Accepted: the requirement is that the agent has it. How long a design is stays the standards' business. |
| A Codex recipient can't take a long design before the relay | The offer is refused, naming Claude; the plan records the gap until core step 3. |
| An agent records a design nobody accepted | Only a file on the default branch can be recorded. [Open question 4](#10-open-questions) asks whether to require a person. |

---

## 6. The tests

Integration tests in `tests/it` use the fake `gh` and Azure server they use today, and a temporary store. A terminal case drives `tj` through `tmux`, as `processes.rs` does. Native cases use a disposable repository.

| Done when | Passes when | Tier |
| --- | --- | --- |
| 1. Missing shape refused | `tj item create` without `--priority` names `--priority`, and nothing is recorded. `--priority urgent` and `--priority P4` name P1, P2 and P3. `create_item` without `affects` names `affects`, and an unlisted part names the listed ones. A repository with no `[parts]` is refused. | Unit for each value, `items.rs`, `mcp.rs` |
| 2. A broken part refuses | With #374 P1, broken, affecting `items`: `tj handoff '#546' --next`, P2 and needing `items`, exits non-zero naming #374, records no offer and opens no tab. `--to` is refused the same way. | Unit for the rule, `handoff.rs` |
| 3. Others start | #550 needing only `ci` starts, and so does `tj handoff '#374' --next`. Equal priority starts. | Unit, `handoff.rs` |
| 4. A person allows one | `tj priority allow ID` in tmux, answered `374`, records the account and host. The repeated handoff starts, and the next is refused. With `CLAUDECODE=1`, under a recorded launch's process, or with piped input, it is refused and records nothing. | `priority.rs`, `processes.rs` |
| 5. Closed or unmarked | With #374 closed, or its `broken` label removed, the handoff starts. | `handoff.rs` |
| 6. Sessions show it | A fake Claude's instructions file and a fake Codex's developer instructions hold #374 and the searches, and the terminal printed it before the client started. | `launch.rs` |
| 7. Upstream | With `[upstream] tj` served by the fake `gh`, `tj:#612` broken affecting `review` refuses work here that needs `tj:review`. | `handoff.rs` |
| 8. Unreachable | The fake `gh` failing: the handoff starts, exits 0 and prints the "couldn't check" line. | `handoff.rs` |
| 9. One shape, searchable | The issue body the fake `gh` receives has the type, the Priority value `P2`, labels and sections; Azure's patch has the type, Priority 2, tags and Markdown format. An owner's field without `P1` to `P3` is refused before anything is recorded, and Azure's Priority 4 reads unspecified. Natively, `gh issue list --label affects:PART` and the type and field search find the new issue. | `github.rs`, `azure.rs`, native `items.rs` |
| 10. The design comes with the item | `--design` naming a file only on a branch is refused. With #602 recording a design on the fake default branch: `tj handoff '#602' --next` to Claude puts its text in the fake Claude's instructions file, and to Codex in its developer instructions; a design too long for Codex's line refuses the offer, and a missing one names its path. A reopened session holding #602 has it again. `tj review` of a pull request closing #602 gives pass 2 the base's design, and a fake reviewer's `design` finding blocks at `HIGH`. | Unit for `Design`, `items.rs`, `handoff.rs`, `launch.rs`, `review.rs` |

Unit tests beside the code:

- Each value's constructor; the request identity changes with every part of the item.
- `Finish` adds a dropped label, and a stored request restores to the same item.
- A body read back gives the same description; a heading inside a code block is not a section.
- An unspecified item lists each gap; an allowance doesn't cover a new blocker.

---

## 7. Running it

1. **Before installing step 1,** resolve any unresolved item request with the current build (`tj item resolve`). Step 1 changes the store's baseline, so the store resets.
   - Old requests stay only in the copy the reset keeps. Their drafts had no shape, so nothing converts them; a repeated old command is a new request, checked like any other.
   - Step 2's `refusals` table and step 5's columns for the offer's design reset the store again.
2. **Rename `tjentic`'s Priority options** to `P1`, `P2` and `P3` and remove the fourth, as the organisation's owner, before step 1 merges. No issue had a value on 20 Dec 2026. Any other owner whose repositories create items does the same, or sets `priority = "labels"`.
3. **Merge step 1** with this repository's `[parts]` and `needs`. Add `[parts]` to every repository that creates items or files review findings, and `[trackers.NAME.kinds]` to any Azure tracker.
4. **Give the open items that matter their shape** with `tj item specify`, #374's kind first, and record each accepted design on its item.
5. **Merge steps 2 to 5 in order.** Each reaches every installed `tj` through its self-update. Add `[upstream] tj = "tjentic/tjentic"` and `"tj:review"` to `needs` where other repositories need TJ's review.

**Rollback:** install the earlier build pinned to its commit and restore the store copy, as [the session docs](../../docs/sessions/README.md#keep-tjentic-current) say. The labels, fields and settings written stay. Earlier builds ignore them: they read only their own keys.

---

## 8. Delivery

Each step is its own pull request into `main`, in this order, linking this design and updating the docs named. The last deletes this design and its requirements.

| Step | Ships | Acceptance cases | Docs | State |
| --- | --- | --- | --- | --- |
| This design | The design, and the requirements' additions of 19 and 20 Dec 2026 | Tommy's acceptance | — | [#603](https://github.com/tjentic/tjentic/pull/603), draft |
| 1. The item's shape | `Item` and `State`, P1 to P3, `Design`, `handoff::Work`, `[parts]` and `needs`, `tj item create`, `specify` and `show`, `create_item`, both trackers' storage and reading, `Finish`, review filing | 1, 9 | `docs/items/README.md`, `azure.md`, `docs/workflows/README.md` | Not started |
| 2. The gate | The rule, `tj handoff`'s check, `tj priority` and `tj priority allow`, the refusals table, the plan's gap | 2, 3, 4, 5, 8 | `docs/workflows/README.md`, `docs/architecture/README.md` | After step 1 |
| 3. Sessions show it | The launch's lines and instructions | 6 | `docs/sessions/README.md` | After step 2 |
| 4. Upstream | `[upstream]`, reading another repository's settings | 7 | `docs/workflows/README.md` | After step 2 |
| 5. The design comes with the item | The offer's design, the recipient's and a reopened session's instructions, `tj review`'s items and pass 2's design, the plan's cases for core steps 3, 5 and 7 | 10 | `docs/workflows/README.md` (handoff and review), `docs/sessions/README.md` | After step 2 |

---

## 9. Rust design checklist

| Decision | Answer |
| --- | --- |
| Crates | The existing package `tj` |
| Modules | `domain::item` holds `Item`, `State`, `Kind`, `Description` with `Problem`, `DoneWhen`, `Design` and `Details`, `Placement`, `Found` and `Unspecified`. `domain::item::handoff`'s offer keeps the design's path and text. `domain::review::Kind` gains `Design`, and `headless::claude::brief::Brief` the items' designs; `cli::review` finds the pull request's items. `domain::item::description` renders and reads the Markdown sections. `domain::item::service` holds `Item::submit` and `resolve`. `domain::part` holds `Part`, `PartName`, `Alias`, `Catalog`, `Affects` and `Needs`. `domain::priority` holds `Priority`, `Work`, `Blocker`, `Unchecked`, `Verdict`, `Refusal`, `Person`, the `Allowances` port and `service::admit` and `allow`. `project::parts` reads `needs`, `[parts]` and `[upstream]`; `project` gains a tracker selection for reading. `github::issues` and `azure` gain the shape; `github::files` reads another repository's committed file. `cli::priority` is new. `handoff::Item` becomes `handoff::Work`. |
| Visibility | As the crate does: library items the binary uses are `pub`, the rest `pub(crate)` or private |
| Wiring | `cli::handoff` reads the default branch's settings, builds the tracker adapters here and upstream, and passes them, the store as `Allowances` and the clock to `priority::service::admit`. `cli::priority` checks the caller, the processes and the terminal, then builds `Person` and calls `allow`. `cli::launch` passes the broken items to both drivers' instructions. |
| Names | `Item` is the domain's item, the module's own name. The local ownership record is `handoff::Work`, since it names work that may have no tracker item. `Found` is what reading an item gives. `Placement` is how an item is placed when it is created. |
| Values | `Kind` and `Priority` parse from fixed names, `Priority` only from `P1`, `P2` and `P3` (`KindError`, `PriorityError`). `Design` is a relative path without `..` (`DesignError`); that it names a file at the default branch is checked where the file is read. `Problem` needs visible text (`ProblemError`). `DoneWhen` needs at least one line, each one line of visible text (`DoneWhenError`). `PartName` and `Alias` are bounded slugs, not `none` (`NameError`). `Part` is built only through `Catalog::part`, which refuses an unlisted part or unknown alias (`PartError`). `Affects` needs at least one part, all of this repository (`AffectsError`). `Placement` keeps `DuplicateFieldError`. |
| Entities | `Item`: identified by its `Created` reference once sent, and before that by its request. `Request`: `TypedUuid<Request>`, as now. `Refusal`: `TypedUuid<Refusal>`, assigned before the store sees it. |
| Aggregates | `Request` owns its unsent `Item` and `Placement`. `Refusal` owns its allowance and its use, and changes only through its methods. |
| State | `item::State`: `Unsent`, then `Open(Created)` through `submit`'s request; a read item is `Open` or `Closed`. `Refusal`: `Refused`, `Allowed { by, at }`, `Used { transfer, at }`, through `allow` and `use_for`, each returning a result. |
| Behaviour | `Item::new`, `Item::submit`, `Item::rank`, `Item::blocks(&Work)`, `Description::render` and `Description::read`, `Catalog::part`, `Needs::with` (the repository's), `Refusal::covers(&[Blocker])`. Free functions: `priority::service::admit`, with no single receiver, and `item::service::resolve`, which acts on a recorded request. |
| Events | None: a refusal's allowance is read by the next handoff, not published |
| Ports | `Tracker` gains `read`, `open(Filter)` (broken, or needing a part) and `specify`, and its methods take `&Item`. The design is read through the same reader as the default branch's settings, and the review's items through its `Forge`. `Requests` is unchanged. `Allowances` is TJ's store. None exists only to be mocked. The clock is passed in. |
| Wire and row types | `github::issues` reads `type`, `labels` and `issue_field_values`, and `github::fields` the owner's issue fields. `azure` reads `System.Tags`, the Priority field, `System.WorkItemType` and `multilineFieldsFormat`. `project::parts` owns the TOML tables; `cli::mcp` its arguments. Each converts with `TryFrom` at the edge; no domain type derives serde. |
| Storage | Diesel on SQLite. `item_requests` replaces `description` with the item's columns, and a new `refusals` table holds each refusal, allowance and use. In step 5 the offer's table gains the design's path and text. The offer and the allowance's use are written in one transaction. The baseline is regenerated, so the store resets as [7](#7-running-it) says. Rows restore through `Request::restore` and `Refusal::restore`. Failures map to `StoreError` as now. |
| Error enums | Each value's own, above. `CheckError` gains `Push`, `Kind { offered }` and `PriorityField { why }`. `ports::ReadError` (not found, denied, unreachable) and `SpecifyError`. `CreateError::Link` becomes `Finish`. `priority::AllowError` (unknown, already allowed, used). `cli::priority`'s `PersonError` (in a session, under a launch, no terminal, declined). The offer's `DesignError` (missing at the default branch, too long for Codex's line). An unreachable tracker is an `Unchecked` warning, not an error. |
| Panics | None beyond `expect` on states the transitions rule out, as `Sending` does today |
| Crates compared | **Markdown sections:** `pulldown-cmark` 0.13.6 (30 Oct 2026, 2,397 dependents), chosen, default features off; `comrak` 1.4.0 (9 Dec 2026, 365), a full syntax tree TJ doesn't need; `markdown` 1.0.0 (Apr 2025, 259); a line scan, which reads a heading inside a code block as a section. **The account and host:** `sysinfo` 0.40, already a dependency, with its `user` feature; `whoami` 2.1.3 (Aug 2026, 514), a new crate. **Parent processes:** `sysinfo`, as `runs_under` uses it. **A terminal:** the standard library's `IsTerminal`. |
| Tests | [Section 6](#6-the-tests): unit tests beside the values, the rule, `Description` and `Refusal`; integration tests in `items.rs`, `mcp.rs`, `github.rs`, `azure.rs`, `launch.rs`, `review.rs`, a new `handoff.rs` and `priority.rs`; native `items.rs` |
| Toolchain | `pulldown-cmark` added and `sysinfo`'s `user` feature. No change to the edition, the pin, the features or the gate. No `unsafe`. |

---

## 10. Open questions

- [ ] **1. Should a session that names no work be refused while a part every change needs is broken?** (owner: Tommy) TJ can't see work typed into a session, so today only handoffs are checked. Refusing `tj claude` unless it names an item (`tj claude '#374'`) would check every start, but block opening a session to read or answer anything. *Recommendation:* no; show what is broken (Done when 6), and revisit when TJ's own view sees the first prompt.
- [ ] **2. Does a sub-item of the broken item count as work on it?** (owner: Tommy) The tracker states the parent, so it needs no judgement. *Recommendation:* yes, direct sub-items only, so a fix split into sub-issues isn't stopped by its own parent.
- [ ] **3. Is "stops mistakes, not forgery" enough for "only a person allows" until TJ's own view or App?** (owner: Tommy) It is the line the review gate holds today. *Recommendation:* accept it, and the plan records the gap with the review status's.
- [ ] **4. May only a person record an item's design?** (owner: Tommy) Requiring the `tj priority allow` check would make "accepted" mean a person said so, but TJ would then hold a design stage again, which you withdrew on 12 Dec 2026 ([vision §5](../../VISION.md#5-how-work-happens)), and you would run a command for each design. *Recommendation:* no; anyone records it through TJ, and only a file on the default branch can be recorded.

---

## 11. Glossary

| Word | Meaning |
| --- | --- |
| Affects | The parts an item breaks or changes: its blast radius |
| Allowance | A person's go-ahead for one refused start |
| Blocks | An open, specified, broken item that ranks higher than the work and affects a part the work needs |
| Broken | An item's mark that the parts it affects are broken now |
| Design | The file an item names in its `## Design`, read at the default branch and given to whoever picks the item up |
| Needs | The parts an item depends on, plus what every change in the repository needs |
| Part | A named piece of a repository, listed in its `[parts]` |
| Priority | P1, P2 or P3, as the [requirements](requirements.md#7-open-questions) define them |
| Rank | An item's priority, or below `P3` for work without one |
| Refusal | A start TJ refused, recorded so a person can allow it |
| Unspecified | A tracker item without TJ's shape, readable but never blocking |
| Upstream | Another repository whose broken parts can stop work here |

Status: Proposed, 19 Dec 2026; revised 20 Dec 2026. Not reviewed independently yet. Not verified, since nothing is built:

- whether GitHub creates a missing label on issue creation (the adapter makes it either way);
- a personal account's issue fields, which need the `read:user` scope this `gh` login lacks;
- Azure's Markdown descriptions on Azure DevOps Server, and that `CONTAINS` on `System.Tags` matches whole tags;
- that GitHub's search finds a path quoted in an issue's body, and that `codex resume` with `-c developer_instructions` gives the resumed thread the new text.

The code was read on 19 Dec 2026 at `bedadf24`.

Sources, read 19 Dec 2026: [the requirements](requirements.md), [`VISION.md`](../../VISION.md), [`AGENTS.md`](../../AGENTS.md), the [review gate design](../review-gate/design.md), the [core design](../core.md)'s step 3 and open questions, [`docs/items`](../../docs/items/README.md), [`docs/workflows`](../../docs/workflows/README.md), [`docs/sessions`](../../docs/sessions/README.md), [`docs/architecture`](../../docs/architecture/README.md); `src/domain/item.rs` and its `ports`, `service` and `handoff`, `src/domain/session.rs` (`Caller`), `src/domain/tracker.rs`, `src/cli/items.rs`, `handoff.rs`, `launch.rs` and `mcp.rs`, `src/github/issues.rs`, `src/azure.rs`, `src/project.rs`, `src/github/pull/filing.rs`, `src/headless.rs`, `src/sqlite/schema.rs`; on 20 Dec 2026, `src/claude.rs`'s instructions file, `src/codex/driver.rs` and `instructions.rs`, `src/headless/claude/brief.rs`, `src/domain/review.rs`, the core design's steps 3, 5 and 7, the [plan](../../plans/migration/PLAN.md)'s withdrawn design guarantee, and Codex's config at `rust-v0.172.0`; GitHub's API for `tjentic`'s issue types and fields and a personal repository's issue types, read with `gh`; GitHub's docs for [issue field values](https://docs.github.com/en/rest/issues/issue-field-values), [creating issues](https://docs.github.com/en/rest/issues/issues#create-an-issue), [issue fields](https://docs.github.com/en/issues/tracking-your-work-with-issues/using-issues/adding-and-managing-issue-fields) and [filtering issues](https://docs.github.com/en/issues/tracking-your-work-with-issues/using-issues/filtering-and-searching-issues-and-pull-requests); Microsoft's [Markdown for work items](https://devblogs.microsoft.com/devops/markdown-support-arrives-for-work-items/); crates.io for the crates compared.
