# Design: what comes first

| Fact | Value |
| --- | --- |
| Status | Accepted by Tommy, 20 Dec 2026, with each open question decided as recommended, on condition that every value is typed and each work-item system is an adapter behind one interface ([4.8](#48-in-the-code)), and with parts named in a plain list, without descriptions ([4.3](#43-parts)). Cut to step 1 with Tommy's approval, 20 Dec 2026: this page designs the fields every work item has, and the later steps are listed in [Delivery](#9-delivery), each to be designed when it is built. The decisions below stand for every step. |
| Level | Full ([requirements](requirements.md#6-blast-radius-and-level)) |
| Requirements | [What comes first](requirements.md), accepted by Tommy on 19 Dec 2026 with his additions of 19 and 20 Dec. This page links them and doesn't repeat them. |
| Work item | [#602](https://github.com/tjentic/tjentic/issues/602) |
| Scope | Step 1, in the Rust crate `tj`: creating, editing and showing work items, `tj review`'s filing, TJ's local database; each repository's `.tjentic/config.toml` and `.tjentic/tracker.toml` |
| Code read | `docs/602-priority` at `bedadf24` (`main` at `244d6464`), 19 and 20 Dec 2026 |

### In 30 seconds

- **The same fields on every work item.** A work item is a GitHub issue or an Azure Boards work item. Each one TJ creates has a type, a priority (P1, P2 or P3), the parts it affects and needs, the problem, when it is done and, once accepted, its design.
- **Kept where the tracker keeps them.** GitHub's and Azure's own type, priority field, labels or tags and description hold them, so their own search finds them and every machine sees them.
- **Nothing half-made.** TJ refuses a work item missing a field before it records anything, reads each one back after creating it, and adds what the tracker dropped.
- **Later steps** use these fields: TJ checks what is broken before it starts work, shows it in each session, and gives the work its design. Each is designed when it is built ([Delivery](#9-delivery)).

---

## 1. How it works

A **part** is a named piece of a repository, such as its review or its CI, listed in the repository's settings. A work item **affects** the parts it breaks or changes, and **needs** the parts its work depends on.

```mermaid
---
config:
  markdownAutoWrap: false
  flowchart:
    wrappingWidth: 400
---
flowchart TB
    agent["An agent or you"]:::outside
    subgraph boundary["TJ"]
        create["Creating and editing work items#58;<br>tj item, create_item"]:::inside
        review["Reviewing#58; tj review"]:::inside
        database[("TJ's local database")]:::inside
    end
    items[("Work items#58; GitHub<br>Issues or Azure Boards")]:::outside
    branch[("Settings and designs<br>on the main branch")]:::outside

    agent -->|"1 gives every field"| create
    create -->|"2 reads the parts<br>and checks the design"| branch
    create -->|"3 records the request"| database
    create -->|"4 writes the fields,<br>then reads them back"| items
    review -->|"5 files findings<br>with every field"| create

    classDef inside fill:#1F6FEB,stroke:#0B3D91,color:#FFFFFF
    classDef outside fill:#F2CC60,stroke:#9A6700,color:#1F2328
```

| # | What moves |
| --- | --- |
| 1 | Type, priority, affects, needs, problem, done when, and optionally the design and details |
| 2 | The repository's parts, and that a named design is a file on the main branch |
| 3 | The request, before GitHub or Azure Boards is contacted, so a repeat never creates a second work item |
| 4 | The type, priority, labels or tags and description; reading back adds any field the tracker dropped |
| 5 | A finding outside the change, as a work item with every field |

<details>
<summary>Diagram spec</summary>

```toml
kind = "boundary"
name = "TJ"
inside.create = { name = "Creating and editing work items: tj item, create_item" }
inside.review = { name = "Reviewing: tj review" }
inside.database = { name = "TJ's local database", kind = "store" }
outside.agent = { name = "An agent or you" }
outside.items = { name = "Work items: GitHub Issues or Azure Boards", kind = "store" }
outside.branch = { name = "Settings and designs on the main branch", kind = "store" }
moves = [
    { source = "agent", target = "create", what = "gives every field", detail = "Type, priority, affects, needs, problem, done when, and optionally the design and details" },
    { source = "create", target = "branch", what = "reads the parts and checks the design", detail = "The repository's parts, and that a named design is a file on the main branch" },
    { source = "create", target = "database", what = "records the request", detail = "The request, before GitHub or Azure Boards is contacted, so a repeat never creates a second work item" },
    { source = "create", target = "items", what = "writes the fields, then reads them back", detail = "The type, priority, labels or tags and description; reading back adds any field the tracker dropped" },
    { source = "review", target = "create", what = "files findings with every field", detail = "A finding outside the change, as a work item with every field" },
]
```

</details>

---

## 2. A worked example

In a repository whose settings list the parts `review`, `ci` and `items`:

1. **An agent files a fault.** It creates a work item: type Bug, priority P1, affects `review`, marked broken, needs `ci`, a problem and two "done when" lines.
   - GitHub gets issue #374: type Bug, Priority P1, labels `broken`, `affects:review` and `needs:ci`, and a description in sections.
2. **A part that isn't listed is refused.** `--affects pins` names `review`, `ci` and `items`, and nothing is recorded.
3. **An old work item gets its fields.** `tj item show '#546'` says it lacks a type, a priority and the parts it affects. `tj item edit '#546'` with those three completes it, keeping its text.
4. **#602's design merges.** An agent runs `tj item edit '#602' --design designs/priority/design.md`; a path only on a branch is refused.
5. **`tj review` finds a `MEDIUM` defect outside a pull request's change.** It files a Bug at P2 that affects the part the reviewer named.

---

## 3. What TJ does and doesn't do

| TJ does | TJ doesn't |
| --- | --- |
| Creates work items with all their fields, and edits and shows them: `tj item create`, `edit` and `show`, and the `create_item` tool | Estimate, schedule, or guess a part from the code ([non-goals](requirements.md#3-non-goals)) |
| Reads the parts each repository lists | Decide whether a work item needs a design, or how one is written or accepted ([vision §5](../../VISION.md#5-how-work-happens)) |
| Files `tj review`'s findings with the same fields | Rename an owner's Priority field, or use GitHub's "blocked by" links or GitHub Projects |

---

## 4. The detail

### 4.1 The fields of a work item

| Field | What it holds | Rule |
| --- | --- | --- |
| Title | What the work is | One line of visible text |
| Type | Bug, Task or Feature | GitHub's default issue types, for organisations and personal accounts alike (checked 19 and 20 Dec 2026) |
| Priority | P1, P2 or P3 | Only those names, Tommy's decision of 20 Dec 2026 |
| Affects | The parts the work item breaks or changes, and whether it says they are **broken** now | At least one, all listed |
| Needs | The parts its work depends on | May be empty, but always stated |
| Problem | What is wrong | Visible text |
| Done when | Each result that finishes it | One or more lines, each one line |
| Design | The path of its accepted design, such as `designs/priority/design.md` | Optional ([4.6](#46-the-work-items-design)) |
| Details | Anything else | Optional |

What each priority means, from the [requirements](requirements.md#7-open-questions):

| Priority | Means |
| --- | --- |
| P1 | Do it now: it stops other work or harms its users, and comes before everything else |
| P2 | Do it next: it matters, but nothing is stopped while it waits |
| P3 | Do it when nothing above it is waiting |

How a work item is created and changed:

- **TJ's `create_item` tool and `tj item create`** both require every field but the optional ones, and list this repository's parts by name.
- **On the command line,** `--needs none` says the work needs no part. A priority given as a word, such as `urgent`, is refused, naming P1, P2 and P3. `--description` is refused, naming `--problem`, `--done-when` and `--details`.
- **`tj item edit REF`** changes only the fields given. A work item without all its fields keeps those it has and needs the rest; its text without sections is kept under Details.
- **Created once.** TJ records each creation in its database before sending it, as it does today, so repeating the same command never creates a second work item.
- **Read back.** After creating it, TJ reads the work item back and adds any field GitHub silently dropped, then links its parent, if one was given. If that fails, repeating the command retries only that step. A work item someone changed in the meantime is left as it is.
- **Sections.** TJ reads the sections in order, Problem, Done when, Design, Details, each once. Everything after the Details heading is details, headings included, so an old body or a finding moved under Details can't add a section. A problem with a section heading of its own is refused.

### 4.2 Where GitHub and Azure Boards keep them

| Field | GitHub Issues | Azure Boards |
| --- | --- | --- |
| Type | The issue type of that name | The work item type the settings map it to |
| Priority | The owner's Priority field, with options named `P1`, `P2` and `P3` | The Priority field: P1 is 1, P2 is 2, P3 is 3 |
| Priority, when the settings say `priority = "labels"` | Label `P1`, `P2` or `P3` | Tag `P1`, `P2` or `P3` |
| Affects, needs | Labels `affects:PART` and `needs:PART` | Tags of the same names |
| Broken | Label `broken` | Tag `broken` |
| Problem, done when, design, details | The issue's description, in Markdown sections | The work item's description, stored as Markdown, in the same sections |

```markdown
## Problem

Each re-review reads the whole pull request again, so rounds never settle.

## Done when

- A re-review reads only what changed since the last one.
- Review rounds stop at a cap.

## Design

`designs/review-rounds/design.md`
```

- **Priority names.** TJ writes and reads only `P1`, `P2` and `P3`. Any other value, such as Azure's 4 or a GitHub option still called "Urgent", makes the work item incomplete ([4.4](#44-work-items-without-the-fields)). TJ never renames an owner's field.
- **The settings.** `.tjentic/tracker.toml`, the file that says where a repository keeps its work items, gains `priority = "field"`, the default, or `"labels"`, for an owner without a Priority field.
- **Azure's types.** An Azure Boards entry in that file gains a `types` table that maps Bug, Task and Feature to work item types, since each process names its types differently. It replaces `work_item_type`, which TJ then refuses, naming the table. A work item whose type the table doesn't map has none of TJ's types, so an edit never converts it unasked.
- **One place, several types.** An Azure Boards destination is its organisation and project, not one type. Finding an interrupted creation, finding a review's earlier work item and judging open or closed each cover every type the table maps, with each type's own closed states.
- **Labels.** TJ creates any label the repository lacks before it creates the issue. A label or tag for a part the repository doesn't list, such as `needs:triage`, is the team's own: TJ neither reads nor removes it.

Checked before anything is recorded:

- **On GitHub,** push access to the repository, since without it GitHub silently drops the type, labels and fields. Then the type among the repository's issue types.
- **The Priority field,** with `"field"`: the owner's field must have the options `P1`, `P2` and `P3`. A field without them is refused, saying to rename its options or use labels. An edit checks it before changing anything.
- **A personal account's fields** need `gh auth refresh -s read:user`, which the refusal says.

What an agent runs to find work items:

| To find | GitHub | Azure Boards (a WIQL query) |
| --- | --- | --- |
| What is broken | `gh issue list -R O/R --label broken` | `[System.Tags] CONTAINS 'broken'` |
| What affects or needs a part | `--label affects:review`, `--label needs:review` | `[System.Tags] CONTAINS 'needs:review'` |
| By type and priority | `gh search issues --repo O/R -- 'type:Bug field.priority:P1'`, or `label:P1` | `[System.WorkItemType] = 'Bug' AND [Microsoft.VSTS.Common.Priority] = 1` |
| What follows a design | `gh search issues --repo O/R -- '"designs/priority/design.md" in:body'` | `[System.Description] CONTAINS WORDS 'designs/priority/design.md'`, a phrase search, since a long-text field takes no plain `CONTAINS` |
| One work item's fields | `tj item show '#374'` | `tj item show 42` |

On 19 Dec 2026 `type:Bug` found two issues in `tjentic`, and `field.priority:Urgent` filtered to none rather than being ignored. On 20 Dec 2026 no `tjentic` issue had a Priority value, so renaming the options loses nothing.

### 4.3 Parts

```toml
# .tjentic/config.toml
parts = ["review", "ci", "items"]   # this repository's parts
needs = ["review", "ci"]            # what every change here needs
```

- **Names.** A part is lowercase letters, digits and `-`, at most 30 characters, and not `none`.
- **Names only.** A part has no description: TJ shows its name wherever it lists parts. Tommy's decision, 20 Dec 2026, since descriptions added nothing.
- **What is refused.** An unlisted part, and a `needs` entry the parts don't list. Step 1 reads and checks `needs` so a mistake shows before step 2 uses it.
- **Read from the main branch,** as TJ reads which plugins a repository selects, so a branch can't loosen its own settings. A part a pull request adds can be used once it merges. `tj review` reads them at the pull request's base, as it reads its other settings.
- **Which main branch.** The same one TJ reads plugins from: the remote's default branch as last fetched, or the local branch when it already contains it. A part or design merged since the last fetch is found after `git fetch`, which the refusal says.
- **No parts listed.** Creating a work item is refused, saying to add `parts`, since every work item affects at least one part.
- **A shared tracker shares its part names.** Labels and tags name no repository, so repositories that keep their work items in one GitHub repository or Azure Boards project share one set of part names.

### 4.4 Work items without the fields

A work item that lacks a field, or has one TJ doesn't accept, such as a priority of 4, is **incomplete**. `tj item show` shows its number, whether it is open, its title and what is missing, and never treats it as an error. `tj item edit REF` completes one ([4.1](#41-the-fields-of-a-work-item)); that is how #374 and the other open work items get theirs.

### 4.5 Findings `tj review` files

`tj review` files findings outside the change as work items, through the same code, so each needs every field:

- **Type:** Bug for a defect, Task otherwise. **Priority:** P2 for a finding of severity `MEDIUM`, P3 for `LOW`; a blocking finding a person ticks to file is P1.
- **Affects:** the part the reviewer names, which its answer must give when the base branch lists parts, from those parts. Not broken. **Needs:** none.
- **Several findings on one file and rule** share one work item, as today: it is a Bug if any is a defect, takes the highest of their priorities, and affects every part they name.
- **Description:** the summary and consequence as the problem, "A review no longer reports this at FILE" as done when, and today's text, with the word TJ finds the work item again by, as details.
- **The review record** keeps each finding's kind, severity and part, so a finding ticked in a later round is filed with its fields.
- **No parts listed.** A base branch that lists no parts files nothing, and the review's comment says so, as the [review gate's D19](../review-gate/design.md#3-decisions) does for any filing failure.

### 4.6 The work item's design

A work item's design is the path of one file in its repository, such as `designs/priority/design.md`. TJ doesn't know what a design is: it carries the file the work item names. Whether a work item needs one, and how it is written and accepted, stays the selected standards' business ([vision §5](../../VISION.md#5-how-work-happens)).

- **Recording it.** `tj item create --design PATH`, `create_item`'s `design`, or later `tj item edit REF --design PATH`, usually once the design's pull request merges. `--design none` removes it.
- **What is checked.** The path is relative, has no `..`, and names a file on the main branch, so a design still in a pull request can't be recorded.
- **"Accepted".** TJ can't see a person accept a design, since it keeps no record of design stages: being on the main branch stands in. Anyone may record one through TJ ([open question 4](#11-open-questions)).

Giving the design to the session that takes the work, and `tj review` checking against it, are step 5 ([Delivery](#9-delivery)).

### 4.7 The database

The new fields change the layout of the table of creation requests, so the first run of step 1 starts a new database and keeps the old one as a copy, as TJ does whenever its layout changes. Requests an earlier build recorded lack the new fields, so nothing converts them: an unfinished one is finished with the earlier build before installing ([8](#8-rolling-it-out)), and a repeated old command is a new request that needs every field.

### 4.8 In the code

There is one `Item` type in `domain::item`. A draft is a work item not yet sent. Each field is a checked type, parsed where the command and the tool take their input, so a work item without its fields can't be built:

| Field | Type |
| --- | --- |
| Title | `Title` (exists) |
| Type | `Kind`: `Bug`, `Task`, `Feature` |
| Priority | `priority::Priority`: `P1` > `P2` > `P3` |
| Affects | `part::Affects`: one or more listed parts, and whether they are broken |
| Needs | `part::Needs`: listed parts, possibly none |
| Problem, done when, design, details | `Description`: `Problem`, `DoneWhen`, optional `Design`, optional `Details` |
| Where it is | `State`: `Unsent`, `Open(Created)` or `Closed(Created)`; `Created` (exists) holds the number and URL |

- **`Item::new`** takes those values and returns an `Unsent` work item. It reads nothing and can't fail: each rule is in its value's constructor.
- **`Item::submit`** is today's `service::create`, moved onto the work item. It records the request before contacting GitHub or Azure Boards, and returns the work item `Open`.
- **`Placement`** holds what creating needs besides the work item: the fields the settings declare, and the parent. They stay off `Item`.
- **The request's identity** is derived as now, from where it goes, every field and the placement. The same command repeats the same request.
- **`Step::Link` becomes `Step::Finish`,** which every request now passes: read back, add dropped fields, link the parent.
- **Reading** a work item returns `Found::Complete(Item)` or `Found::Incomplete(Incomplete)`, which keeps the fields it could read.
- **Typed values only.** Every field, setting and reply is parsed into its own type where it enters TJ: the command line, the `create_item` tool, the settings files, GitHub's and Azure's replies and the database. No field is a string the code reads again later. Tommy's condition, 20 Dec 2026.
- **One interface for every work-item system.** GitHub Issues and Azure Boards are each an adapter behind the `Tracker` port. `Item` and its values know nothing of either: an adapter maps each field to its system's own type, priority, labels or tags and description. Another system, such as Jira, is added as one more adapter and one more entry kind in `.tjentic/tracker.toml`. Tommy's condition, 20 Dec 2026.
- **`domain::item::handoff::Item`,** TJ's local record of who holds a piece of work, is renamed `handoff::Work`, since it may name a task with no work item. Its database table keeps its name.

---

## 5. Decisions

These stand for every step. D7 to D11, D15 and D16 are for later steps, which build on them.

| # | Question | Chosen | Rejected because |
| --- | --- | --- | --- |
| D1 | Where the fields live | GitHub's and Azure's own type, priority field, labels or tags, and description | TJ's database: other machines wouldn't see them ([constraints](requirements.md#4-constraints)). Conventions in the text: not searchable as a filter. |
| D2 | GitHub priority | The owner's Priority field; labels by setting | Labels only: the field is GitHub's own priority, shown and sorted in issues and projects. The field only: an owner without one couldn't use TJ. Detecting which: each read could disagree with the last. |
| D3 | Parts on GitHub | Labels | Multi-select issue fields: they belong to the owner, but parts belong to each repository. |
| D4 | How a work item says "broken" | One `broken` mark for the work item | A mark per part: two labels for every part, and the requirements speak of the work item, "removes its broken mark". |
| D5 | Type among the fields | Yes: Bug, Task, Feature, as GitHub's and Azure's own types | Leaving it out: it is the category both already search by, and Tommy's question asked for one. |
| D6 | The code's type | One `Item` with a `State` | A separate draft type beside it: Tommy's decision, 19 Dec 2026, so no field is declared twice. |
| D7 | Where the check runs | `tj handoff`, before the handoff is recorded | The new session's start: its refusal would show in a tab the agent can't see. |
| D8 | How a person is told from an agent | The clients' variables, parent processes and a terminal prompt | A desktop dialog: none over SSH, and the database is still writable. A PIN: its hash is in a file the agent can overwrite. Claude's `--disallowedTools`: Claude only, and `env tj` gets past it. |
| D9 | Where a go-ahead is recorded | TJ's database, shown by `tj priority` | A comment on the work item: agents write with the same login, so it proves nothing more. |
| D10 | How far other repositories reach | Only those a repository names | Following chains: a repository would be stopped by one it never named. |
| D11 | GitHub or Azure Boards unreachable | Start and warn, for each place read | Tommy's decision ([requirements](requirements.md#7-open-questions)) |
| D12 | Description format | Markdown in both, read with `pulldown-cmark` | Azure's HTML: its editor rewrites markup, so reading it back is guesswork. |
| D13 | Priority names | `P1` to `P3` only; an owner renames its field's options to match | Mapping the field's own words, such as "Urgent", to P names: one priority would have two names, which Tommy ruled out on 20 Dec 2026. |
| D14 | How a work item records its design | A `## Design` section holding a path | An issue field: the owner's, so a personal account or another owner lacks it. Finding the design by the work item its page names: that is a standard's page layout, which TJ never relies on ([vision §6](../../VISION.md#6-what-tj-never-does)). A link pinned to a commit: an accepted change to the design wouldn't reach the work. |
| D15 | How a new session gets the design | Its text in TJ's instructions | The path in the handoff's message: the agent would have to choose to read it. The text in the first prompt: the prompt goes on both clients' command lines. |
| D16 | Which copy review checks against | The base branch's | The pull request's own: it could loosen what it is checked against. |

---

## 6. What could go wrong

| Risk | What is done about it |
| --- | --- |
| A repository lists no parts and can't create work items | The refusal says to add `parts`. [Rolling it out](#8-rolling-it-out) adds them where TJ files work items. |
| GitHub silently drops a value TJ sent | The checks refuse without push access or the field. Reading back adds what is missing, or leaves the request open to retry. |
| An Azure DevOps Server can't store Markdown | Azure refuses the work item, so nothing half-filled is created. Not checked against a server yet; the docs say a server must store Markdown. |
| The Priority field is hidden from some readers (`tjentic`'s is for organisation members only) | Their work items read as incomplete. Accepted: Tommy reads as a member. |
| An old request is lost when the database starts again | [Rolling it out](#8-rolling-it-out) finishes pending requests first; the copy stays. |
| An owner's Priority field still has words, as `tjentic`'s does | The checks refuse creating work items until its options are `P1`, `P2` and `P3`, and existing values read as incomplete. [Rolling it out](#8-rolling-it-out) renames `tjentic`'s first. |
| The main branch is this clone's, not GitHub's | An unpushed commit to the local main branch counts, as it does for plugins, and a merge not yet fetched isn't seen until `git fetch`. Accepted: the refusal says to fetch. |
| An agent records a design nobody accepted | Only a file on the main branch can be recorded. Accepted: anyone may record one through TJ ([open question 4](#11-open-questions)). |

---

## 7. The tests

Integration tests in `tests/it` use the fake `gh` and Azure server they use today, and a temporary database. Native cases use a disposable repository.

| Done when | Passes when | Where |
| --- | --- | --- |
| 1. Missing fields refused | `tj item create` without `--priority` names `--priority`, and nothing is recorded. `--priority urgent` and `--priority P4` name P1, P2 and P3. `create_item` without `affects` names `affects`, and an unlisted part names the listed ones. A repository with no `parts` is refused. `--design` naming a file only on a branch is refused. | Unit tests for each value, `items.rs`, `mcp.rs` |
| 9. The same fields, searchable | The issue the fake `gh` receives has the type, the Priority value `P2`, labels and sections; Azure's has the type, Priority 2, tags and the Markdown format. An owner's field without `P1` to `P3` is refused before anything is recorded, and Azure's Priority 4 reads as incomplete. Natively, `gh issue list --label affects:PART` and the type and field search find the new issue. | `github.rs`, `azure.rs`, native `items.rs` |

Unit tests beside the code:

- each value's constructor, and that the request's identity changes with every field;
- reading back adds a dropped label, and a stored request restores to the same work item;
- a description read back gives the same sections, a heading inside a code block is not a section, and a `## Design` heading inside the details stays details;
- an incomplete work item lists each gap.

---

## 8. Rolling it out

1. **Before installing step 1,** finish any unfinished request to create a work item with the current build (`tj item resolve`), and let open pull-request waits and waiting handoffs finish. Step 1 changes the database's layout, so TJ starts a new one and keeps the old one as a copy. That is the project's rule while the database's layout is in development ([`AGENTS.md`](../../AGENTS.md#verify-a-contribution)).
2. **Rename `tjentic`'s Priority options** to `P1`, `P2` and `P3` and remove the fourth, as the organisation's owner, before step 1 merges. No issue had a value on 20 Dec 2026. Any other owner whose repositories create work items does the same, or uses `priority = "labels"`.
3. **Merge step 1** with this repository's `parts` and `needs`. Add `parts` to every repository that creates work items or files review findings, and the `types` table to any Azure Boards entry.
4. **Complete the open work items that matter** with `tj item edit`, #374 first, and record each accepted design on its work item.

**Going back:** first revert what step 1 added to `.tjentic/tracker.toml`, `priority` and `types`, putting `work_item_type` back: earlier builds refuse keys they don't know there, and step 1 refuses `work_item_type`, so no Azure Boards entry suits both. `parts` and `needs` in `.tjentic/config.toml` can stay, since earlier builds read only its `[review]` table. Then install the earlier build pinned to its commit and restore the database copy, as [the session docs](../../docs/sessions/README.md#keep-tjentic-current) say. The labels and fields written stay, and earlier builds ignore them.

**A machine not yet updated** refuses the new tracker settings the same way, so a repository adds them only once its machines run step 1's build. `tj` updates itself from `main` when a session starts.

---

## 9. Delivery

Each step is its own pull request into `main`, linking this design and updating the docs it changes. Steps 2 to 5 are designed when each is built, against the requirements and the decisions above, and each adds its design here before its code. The last deletes this design and its requirements.

| Step | Ships | Requirements' Done when | State |
| --- | --- | --- | --- |
| This design | The design, and the requirements' additions of 19 and 20 Dec 2026 | Tommy's acceptance | [#603](https://github.com/tjentic/tjentic/pull/603), accepted, cut to step 1 |
| 1. The fields | Every field on every work item, `parts` and `needs`, `tj item create`, `edit` and `show`, `create_item`, the fields in GitHub and Azure Boards, reading back, review's filing | 1, 9 | [#611](https://github.com/tjentic/tjentic/pull/611) |
| 2. The check | `tj handoff` refuses work that needs a part a more important open work item says is broken; a person allows one start with `tj priority allow`; `tj priority` lists what is broken | 2, 3, 4, 5, 8 | To be designed |
| 3. Sessions show it | Each session shows what is broken before its first prompt | 6 | To be designed |
| 4. Other repositories | A repository names others whose broken parts stop its work | 7 | To be designed |
| 5. The design comes with the work item | The session that takes a work item gets its design, and `tj review` checks the change against it | 10 | To be designed |

---

## 10. Rust design checklist

For step 1.

| Decision | Answer |
| --- | --- |
| Crates | The existing package `tj` |
| Modules | `domain::item` holds `Item`, `State`, `Kind`, `Placement`, `Found` and `Incomplete`. `domain::item::description` holds `Description` with `Problem`, `DoneWhen`, `Design` and `Details`, and writes and reads the Markdown sections. `domain::item::service` holds `Item::submit` and `resolve`. `domain::part` holds `Part`, `Name`, `Parts`, `Affects` and `Needs`. `domain::priority` holds `Priority`. `project::parts` reads `parts` and `needs`, `project::design` checks a design is on the main branch, and `project` gains choosing where to read work items. `github::issues` and `azure` gain the fields. `handoff::Item` becomes `handoff::Work`. |
| Visibility | As the crate does: library items the binary uses are `pub`, the rest `pub(crate)` or private |
| Wiring | `cli::items` and `cli::mcp` read the main branch's parts, build the GitHub or Azure Boards adapter and pass them, the database and the clock to `Item::submit`. `cli::review` reads the parts at the base and passes them to the filing. |
| Names | `Item` is the domain's work item, the module's own name. TJ's local record of who holds work is `handoff::Work`, since it may name a task with no work item. `Found` is what reading a work item gives. `Placement` is where a new work item goes. `Parts` is a repository's list of parts. |
| Values | `Kind` and `Priority` parse from fixed names, `Priority` only from `P1`, `P2` and `P3`. `Problem` needs visible text. `DoneWhen` needs at least one line, each one line of visible text. `Design` is a relative path without `..`; that it names a file on the main branch is checked where the file is read. `part::Name` is a bounded name, not `none`. `Part` is built only through `Parts::part`, which refuses an unlisted part. `Affects` needs at least one part. `Placement` keeps `DuplicateFieldError`. Each has its own error. |
| Entities | `Item`: identified by its `Created` number once sent, and before that by its request. `Request`: `TypedUuid<Request>`, as now. |
| Aggregates | `Request` owns its unsent `Item` and `Placement`. |
| State | `item::State`: `Unsent`, then `Open(Created)` through `submit`'s request; a work item read back is `Open` or `Closed`. |
| Behaviour | `Item::new`, `Item::submit`, `Description::render` and `Description::read`, `Parts::part`, `Parts::affects` and `Parts::needs`. A free function: `item::service::resolve`, which acts on a recorded request. |
| Events | None |
| Ports | `Tracker` gains `read` and `edit`, and its methods take `&Item`. `Requests` is unchanged. None exists only to be mocked. The clock is passed in. |
| Wire and row types | `github::issues` reads `type`, `labels` and `issue_field_values`, and the owner's issue fields. `azure` reads `System.Tags`, the Priority field, `System.WorkItemType` and `multilineFieldsFormat`. `project::parts` owns the TOML tables, `cli::mcp` its arguments. Each converts with `TryFrom` at the edge; no domain type derives serde. |
| Storage | Diesel on SQLite. `item_requests` replaces `description` with the work item's columns. The migrations' baseline is regenerated, so the database starts again as [8](#8-rolling-it-out) says. Rows restore through `Request::restore`. Failures map to `StoreError` as now. |
| Error enums | Each value's own, above. `CheckError` gains `Push`, `Kind { offered }` and `PriorityField { why }`. `ports::ReadError` (not found, denied, unreachable) and `EditError`. `CreateError::Link` becomes `Finish`. |
| Panics | None beyond `expect` on states the transitions rule out, as `Sending` does today |
| Crates compared | **Markdown sections:** `pulldown-cmark` 0.13.6 (30 Oct 2026, 2,397 dependents), chosen, default features off; `comrak` 1.4.0 (9 Dec 2026, 365), a full syntax tree TJ doesn't need; `markdown` 1.0.0 (Apr 2025, 259); a line scan, which reads a heading inside a code block as a section. |
| Tests | [Section 7](#7-the-tests): unit tests beside the values and `Description`; integration tests in `items.rs`, `mcp.rs`, `github.rs`, `azure.rs` and `review.rs`; native `items.rs` |
| Toolchain | `pulldown-cmark` added. No change to the edition, the pin, the features or the checks. No `unsafe`. |

---

## 11. Open questions

All decided by Tommy, 20 Dec 2026, as recommended. Questions 1 to 3 shape steps 2 and 3.

- [x] **1. Should a session that names no work be refused while a part every change needs is broken?** (owner: Tommy) TJ can't see work typed into a session. *Decided:* no; the session shows what is broken, and this is revisited when TJ's own view sees the first prompt.
- [x] **2. Does a sub-issue of the broken work item count as work on it?** (owner: Tommy) *Decided:* yes, direct sub-issues only, so a fix split into sub-issues isn't stopped by its own parent.
- [x] **3. Is "stops mistakes, not forgery" enough for "only a person allows" until TJ's own view or App?** (owner: Tommy) It is the line the review gate holds today. *Decided:* accept it, and the plan records the gap with the review status's.
- [x] **4. May only a person record a work item's design?** (owner: Tommy) Requiring a person's check would make TJ keep a design stage again, which you withdrew on 12 Dec 2026 ([vision §5](../../VISION.md#5-how-work-happens)). *Decided:* no; anyone records it through TJ, and only a file on the main branch can be recorded.

---

## 12. Glossary

| Word | Meaning |
| --- | --- |
| Affects | The parts a work item breaks or changes: its blast radius |
| Broken | A work item's mark that the parts it affects are broken now |
| Design | The file a work item names in its `## Design` section, on the main branch |
| Incomplete | A work item missing a field TJ needs, or holding one TJ doesn't accept |
| Needs | The parts a work item depends on; the repository's `needs` are what every change there needs |
| Part | A named piece of a repository, listed in its `parts` |
| Priority | P1, P2 or P3, as the [requirements](requirements.md#7-open-questions) define them |
| Work item | A GitHub issue or an Azure Boards work item |

Not verified:

- whether GitHub creates a missing label when an issue uses it (TJ creates it either way);
- a personal account's issue fields, which need the `read:user` scope this `gh` login lacks;
- Azure's Markdown descriptions on Azure DevOps Server, and that `CONTAINS` on `System.Tags` matches whole tags;
- that GitHub's search finds a path quoted in an issue's description.

The code was read on 19 and 20 Dec 2026 at `bedadf24`.

Sources, read 19 and 20 Dec 2026: [the requirements](requirements.md), [`VISION.md`](../../VISION.md), [`AGENTS.md`](../../AGENTS.md), the [review gate design](../review-gate/design.md), [`docs/items`](../../docs/items/README.md), [`docs/workflows`](../../docs/workflows/README.md), [`docs/sessions`](../../docs/sessions/README.md); `src/domain/item.rs` and its `ports`, `service` and `handoff`, `src/domain/tracker.rs`, `src/cli/items.rs` and `mcp.rs`, `src/github/issues.rs`, `src/azure.rs`, `src/project.rs`, `src/github/pull/filing.rs`, `src/headless.rs`, `src/sqlite/schema.rs`; GitHub's API for `tjentic`'s issue types and fields and a personal repository's issue types, read with `gh`; GitHub's docs for [issue field values](https://docs.github.com/en/rest/issues/issue-field-values), [creating issues](https://docs.github.com/en/rest/issues/issues#create-an-issue), [issue fields](https://docs.github.com/en/issues/tracking-your-work-with-issues/using-issues/adding-and-managing-issue-fields) and [filtering issues](https://docs.github.com/en/issues/tracking-your-work-with-issues/using-issues/filtering-and-searching-issues-and-pull-requests); Microsoft's [Markdown for work items](https://devblogs.microsoft.com/devops/markdown-support-arrives-for-work-items/); crates.io for the crates compared.
