# Design: what comes first

| Fact | Value |
| --- | --- |
| Status | Accepted by Tommy, 20 Dec 2026, with each open question decided as recommended, on condition that every value is typed and each work-item system is an adapter behind one interface ([4.13](#413-in-the-code)), and with parts named in a plain list, without descriptions ([4.3](#43-parts)). Later on 20 Dec 2026, TJ's review's findings were answered in 4, 6, 7 and 8, without changing a decision; Tommy has yet to see those answers |
| Level | Full ([requirements](requirements.md#6-blast-radius-and-level)) |
| Requirements | [What comes first](requirements.md), accepted by Tommy on 19 Dec 2026 with his additions of 19 and 20 Dec. This page links them and doesn't repeat them. |
| Work item | [#602](https://github.com/tjentic/tjentic/issues/602) |
| Scope | TJ, the Rust crate `tj`: creating work items, `tj handoff`, starting sessions, `tj review`, TJ's local database; each repository's settings, `.tjentic/config.toml` and `.tjentic/tracker.toml` |
| Code read | `docs/602-priority` at `bedadf24` (`main` at `244d6464`), 19 and 20 Dec 2026 |

### In 30 seconds

- **The same fields on every work item.** A work item is a GitHub issue or an Azure Boards work item. Each one TJ creates has a type, a priority (P1, P2 or P3), the parts it affects and needs, the problem, when it is done and, once accepted, its design. GitHub's and Azure's own fields, labels and tags hold them, so their own search finds them.
- **TJ checks before it starts work.** `tj handoff` refuses work that needs a part a more important open work item says is broken, and names that work item. A person allows one start from their own terminal.
- **Nobody has to ask.** Every session starts by showing what is broken. If GitHub or Azure Boards can't be reached, the work starts with a warning.
- **The design comes with the work.** The session that takes a work item gets its design in its instructions, and `tj review` checks the change against it.
- **Limits.** TJ checks only work it starts, not work typed into an open session. "Only a person" stops an agent's mistake, not a deliberate forgery. Subagents the clients start themselves don't get the design yet.

---

## 1. How it works

### 1.1 What TJ talks to

A **part** is a named piece of a repository, such as its review or its CI, listed in the repository's settings. A work item **affects** the parts it breaks or changes, and **needs** the parts its work depends on.

```mermaid
---
config:
  markdownAutoWrap: false
  flowchart:
    wrappingWidth: 400
---
flowchart TB
    agent["An agent in a session"]:::outside
    subgraph boundary["TJ"]
        create["Creating work items"]:::inside
        check["Starting work#58; tj handoff"]:::inside
        database[("TJ's local database")]:::inside
        allow["Allowing one start#58;<br>tj priority allow"]:::inside
        review["Reviewing#58; tj review"]:::inside
    end
    items[("Work items#58; GitHub<br>Issues or Azure Boards")]:::outside
    branch[("Settings and designs<br>on the main branch")]:::outside
    others[("Other repositories")]:::outside
    person(["You"]):::outside
    session["The session that<br>takes the work"]:::outside

    agent -->|"1 creates a<br>work item"| create
    create -->|"2 writes its fields"| items
    agent -->|"3 hands off work"| check
    check -->|"4 reads parts<br>and the design"| branch
    check -->|"5 reads what<br>is broken"| items
    check -->|"6 reads what is<br>broken there"| others
    check -->|"7 records a<br>refused start"| database
    person -->|"8 allows one start"| allow
    allow -->|"9 records who<br>allowed it"| database
    check -->|"10 opens it<br>with the design"| session
    review -->|"11 reads the design"| branch

    classDef inside fill:#1F6FEB,stroke:#0B3D91,color:#FFFFFF
    classDef outside fill:#F2CC60,stroke:#9A6700,color:#1F2328
```

| # | What moves |
| --- | --- |
| 1 | The agent gives every field: type, priority, affects, needs, problem, done when |
| 2 | TJ writes the type, priority, labels or tags and description |
| 3 | The agent asks TJ to start work in another session |
| 4 | TJ reads the repository's parts and the work item's design from the main branch |
| 5 | TJ reads the open work items marked broken |
| 6 | TJ reads the broken work items of each repository the settings name |
| 7 | TJ records why the start was refused |
| 8 | You confirm in your own terminal |
| 9 | The next handoff of that work uses the go-ahead once |
| 10 | The new session's instructions hold the work item's design |
| 11 | The reviewer checks the change against the design |

<details>
<summary>Diagram spec</summary>

```toml
kind = "boundary"
name = "TJ"
inside.create = { name = "Creating work items" }
inside.check = { name = "Starting work: tj handoff" }
inside.allow = { name = "Allowing one start: tj priority allow" }
inside.review = { name = "Reviewing: tj review" }
inside.database = { name = "TJ's local database", kind = "store" }
outside.agent = { name = "An agent in a session" }
outside.person = { name = "You", kind = "person" }
outside.items = { name = "Work items: GitHub Issues or Azure Boards", kind = "store" }
outside.branch = { name = "Settings and designs on the main branch", kind = "store" }
outside.others = { name = "Other repositories", kind = "store" }
outside.session = { name = "The session that takes the work" }
moves = [
    { source = "agent", target = "create", what = "creates a work item", detail = "The agent gives every field: type, priority, affects, needs, problem, done when" },
    { source = "create", target = "items", what = "writes its fields", detail = "TJ writes the type, priority, labels or tags and description" },
    { source = "agent", target = "check", what = "hands off work", detail = "The agent asks TJ to start work in another session" },
    { source = "check", target = "branch", what = "reads parts and the design", detail = "TJ reads the repository's parts and the work item's design from the main branch" },
    { source = "check", target = "items", what = "reads what is broken", detail = "TJ reads the open work items marked broken" },
    { source = "check", target = "others", what = "reads what is broken there", detail = "TJ reads the broken work items of each repository the settings name" },
    { source = "check", target = "database", what = "records a refused start", detail = "TJ records why the start was refused" },
    { source = "person", target = "allow", what = "allows one start", detail = "You confirm in your own terminal" },
    { source = "allow", target = "database", what = "records who allowed it", detail = "The next handoff of that work uses the go-ahead once" },
    { source = "check", target = "session", what = "opens it with the design", detail = "The new session's instructions hold the work item's design" },
    { source = "review", target = "branch", what = "reads the design", detail = "The reviewer checks the change against the design" },
]
```

</details>

### 1.2 Does TJ start the work?

```mermaid
---
config:
  markdownAutoWrap: false
  flowchart:
    wrappingWidth: 400
---
flowchart TB
    start(["An agent hands off work"])
    read{"Can TJ read the work items?"}
    warn["TJ says it couldn't check"]
    broken{"Does an open work<br>item say a part this<br>work needs is broken?"}
    starts("The work starts")
    higher{"Is that work item's priority<br>higher than the work's?"}
    same{"Is the work on that<br>work item itself?"}
    allowed{"Has a person allowed<br>this one start?"}
    refuse("TJ refuses and names<br>the broken work item")

    start --> read
    read -->|"no"| warn
    read -->|"yes"| broken
    warn --> starts
    broken -->|"no"| starts
    broken -->|"yes"| higher
    higher -->|"no"| starts
    higher -->|"yes"| same
    same -->|"yes"| starts
    same -->|"no"| allowed
    allowed -->|"yes"| starts
    allowed -->|"no"| refuse
```

<details>
<summary>Diagram spec</summary>

```toml
kind = "decision-flow"
start = { text = "An agent hands off work", then = "read" }
questions.read = { text = "Can TJ read the work items?", answers = { no = "warn", yes = "broken" } }
questions.broken = { text = "Does an open work item say a part this work needs is broken?", answers = { no = "starts", yes = "higher" } }
questions.higher = { text = "Is that work item's priority higher than the work's?", answers = { no = "starts", yes = "same" } }
questions.same = { text = "Is the work on that work item itself?", answers = { yes = "starts", no = "allowed" } }
questions.allowed = { text = "Has a person allowed this one start?", answers = { yes = "starts", no = "refuse" } }
steps.warn = { text = "TJ says it couldn't check", then = "starts" }
outcomes.starts = { text = "The work starts" }
outcomes.refuse = { text = "TJ refuses and names the broken work item" }
```

</details>

### 1.3 A handoff, in order

```mermaid
sequenceDiagram
    participant A as Agent
    participant H as tj handoff
    participant B as Main branch
    participant W as Work items, here and in other repositories
    participant D as TJ's local database
    participant S as New session
    A->>H: tj handoff '#546' --next ... --lane L4 --reason ...
    H->>B: the repository's parts and what every change needs
    H->>W: read #546, then the open work items marked broken
    W-->>H: #546 is P2 and needs items
    W-->>H: #374 is P1, broken, and affects review
    H->>D: has a person allowed this start?
    alt a broken work item blocks it and nobody allowed it
        H->>D: record the refused start
        H-->>A: refused, naming #374 and tj priority allow ID
    else nothing blocks it, or a person allowed it
        H->>B: read #546's design
        H->>D: record the handoff, using up any go-ahead
        H->>S: open the session, its instructions holding the design
    end
```

---

## 2. A worked example

In a repository whose settings say every change needs its `review` part:

1. **An agent files a fault.** It creates a work item: type Bug, priority P1, affects `review`, marked broken, needs `ci`, a problem and two "done when" lines.
   - GitHub gets issue #374: type Bug, Priority P1, labels `broken`, `affects:review` and `needs:ci`.
2. **Another agent hands off #546** (P2, needs `items`).
   - Every change here needs `review`, #374 is more important, and it says `review` is broken, so TJ refuses: "TJ won't start #546 (P2): it needs review, which #374 (P1) says is broken."
   - Handing off #374 itself starts as usual.
3. **Tommy allows the one start.** In his own terminal he runs `tj priority allow 3f2a9c1e`, reads why it was refused, and types `374` to confirm.
   - The agent repeats the handoff, and it starts. TJ records "allowed by tommy@arch, 14:02".
   - Handing off #551 next is refused again.
4. **#374's fix merges and #374 closes.** Nothing is refused, and new sessions no longer list it.
5. **#602's design is accepted and merges.** An agent runs `tj item edit '#602' --design designs/priority/design.md`.
   - The next `tj handoff '#602' --next "Build step 1"` opens a session whose instructions hold that design.
   - `tj review` of step 1's pull request checks the code against it.

---

## 3. What TJ does and doesn't do

| TJ does | TJ doesn't |
| --- | --- |
| Creates work items with all their fields, and edits and shows them: `tj item create`, `edit` and `show`, and the `create_item` tool | Estimate, schedule, or guess a part from the code ([non-goals](requirements.md#3-non-goals)) |
| Reads the parts each repository lists, and the other repositories it names | Decide whether a work item needs a design, or how one is written or accepted ([vision §5](../../VISION.md#5-how-work-happens)) |
| Checks every `tj handoff`, and lists what is broken with `tj priority` | Check work a session starts without TJ seeing it ([open question 1](#11-open-questions)) |
| Records a person's go-ahead for one start, `tj priority allow` | Stop an agent that edits work items or TJ's database itself, or rebuilds `tj` ([4.6](#46-a-person-allows-one-start)) |
| Tells each session what is broken, gives it its work item's design, and has `tj review` check against that design | Use GitHub's "blocked by" links or GitHub Projects |

---

## 4. The detail

### 4.1 The fields of a work item

| Field | What it holds | Rule |
| --- | --- | --- |
| Title | What the work is | One line of visible text |
| Type | Bug, Task or Feature | GitHub's default issue types, for organisations and personal accounts alike (checked 19 Dec 2026) |
| Priority | P1, P2 or P3 | Only those names, Tommy's decision of 20 Dec 2026 |
| Affects | The parts the work item breaks or changes, and whether it says they are **broken** now | At least one, all of this repository |
| Needs | The parts its work depends on, here or in another repository | May be empty, but always stated |
| Problem | What is wrong | Visible text |
| Done when | Each result that finishes it | One or more lines, each one line |
| Design | The path of its accepted design, such as `designs/priority/design.md` | Optional ([4.12](#412-the-work-items-design)) |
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
- **`tj item edit REF`** gives an existing work item its fields. One without them needs every field. One with them changes only the fields given, such as `--design PATH` or `--priority P1`.
- **Created once.** TJ records each creation in its database before sending it, as it does today, so repeating the same command never creates a second work item.
- **Read back.** After creating it, TJ reads the work item back and adds any field GitHub silently dropped, then links its parent, if one was given. If that fails, repeating the command retries only that step.
- **Sections.** TJ reads the sections in order, Problem, Done when, Design, Details, each once. Everything after the Details heading is details, headings included, so an old body or a finding moved under Details can't add a section. A problem with a section heading of its own is refused.

### 4.2 Where GitHub and Azure Boards keep them

| Field | GitHub Issues | Azure Boards |
| --- | --- | --- |
| Type | The issue type of that name | The work item type the settings map it to |
| Priority | The owner's Priority field, with options named `P1`, `P2` and `P3` | The Priority field: P1 is 1, P2 is 2, P3 is 3 |
| Priority, when the settings say `priority = "labels"` | Label `P1`, `P2` or `P3` | Tag `P1`, `P2` or `P3` |
| Affects, needs | Labels `affects:PART`, `needs:PART`, and `needs:REPO:PART` for another repository's part | Tags of the same names |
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

- **Priority names.** TJ writes and reads only `P1`, `P2` and `P3`. Any other value, such as Azure's 4 or a GitHub option still called "Urgent", makes the work item incomplete ([4.10](#410-work-items-without-the-fields)). TJ never renames an owner's field.
- **The settings.** `.tjentic/tracker.toml`, the file that says where a repository keeps its work items, gains `priority = "field"`, the default, or `"labels"`, for an owner without a Priority field.
- **Azure's types.** An Azure Boards entry in that file gains a `types` table that maps Bug, Task and Feature to work item types, since each process names its types differently. It replaces `work_item_type`, which TJ then refuses, naming the table.
- **One place, several types.** An Azure Boards destination is its organisation and project, not one type. Finding an interrupted creation, finding a review's earlier work item and judging open or closed each cover every type the table maps, with each type's own closed states.
- **Labels.** TJ creates any label the repository lacks before it creates the issue.

Checked before anything is recorded:

- **On GitHub,** push access to the repository, since without it GitHub silently drops the type, labels and fields. Then the type among the repository's issue types.
- **The Priority field,** with `"field"`: the owner's field must have the options `P1`, `P2` and `P3`. A field without them is refused, saying to rename its options or use labels.
- **A personal account's fields** need `gh auth refresh -s read:user`, which the refusal says.

What an agent runs to find work items, which TJ also tells each session ([4.7](#47-what-a-session-and-tj-priority-show)):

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
parts = ["review", "ci", "items"]       # this repository's parts
needs = ["review", "ci", "tj:review"]   # what every change here needs

[other-repositories]                     # each by the short name parts here use for it
tj = "tjentic/tjentic"
```

- **Names.** A part is lowercase letters, digits and `-`, at most 30 characters, and not `none`. A short name for another repository is the same, at most 12, so `needs:REPO:PART` fits GitHub's 50-character labels.
- **Names only.** A part has no description: TJ shows its name wherever it lists parts. Tommy's decision, 20 Dec 2026, since descriptions added nothing.
- **What is refused.** An unlisted part, an unknown short name, a short name for this repository, and a `needs` entry the parts don't list.
- **Read from the main branch,** as TJ reads which plugins a repository selects, so a branch can't loosen its own check. A part a pull request adds can be used once it merges.
- **Which main branch.** The same one TJ reads plugins from: the remote's default branch as last fetched, or the local branch when it already contains it. A part or design merged since the last fetch is found after `git fetch`, which the refusal says. A local commit not yet pushed counts, as it does for plugins; [6](#6-what-could-go-wrong) lists it.
- **No parts listed.** Creating a work item is refused, saying to add `parts`, since every work item affects at least one part. Nothing is checked at a handoff.

### 4.4 The rule

The **work** is what a start is for: a work item, or a task without one. Its priority is its work item's. A task, or a work item missing fields, counts as lower than P3. It needs what its work item needs, plus the repository's `needs`.

An open work item **blocks** the work when all of these are true:

- it has all its fields and is marked broken, here or in another repository the settings name;
- its priority is strictly higher than the work's;
- a part it affects is one the work needs, another repository's part counting as `REPO:PART` here;
- it isn't the work's own work item, nor that work item's direct parent, since a sub-issue's work is work on its parent ([open question 2](#11-open-questions)). Reading the work's own work item reads its parent too: GitHub's sub-issue parent, or Azure's parent link.

The rule uses only what work items say ([goal 3](requirements.md#2-goals)).

- **No deadlock.** Only a strictly higher priority blocks. Of two broken work items that need each other's parts, the higher one starts, and two of equal priority both do.
- **One mark per work item.** A broken work item marks every part it affects broken, so a fault in one part belongs in its own work item.
- **A shared tracker shares its part names.** Labels and tags name no repository, so repositories that keep their work items in one GitHub repository or Azure Boards project share one set of part names: a part means the same in each, or they name their parts apart. An Azure Boards entry's area path narrows what TJ reads to that area.

### 4.5 Every command that starts or takes work

| Command | What it does | Checked | Why |
| --- | --- | --- | --- |
| `tj handoff TASK` | Starts a task in a new tab | Yes: what every change needs, at the lowest priority | A task with no work item still needs what every change needs |
| `tj handoff ITEM --next` | A new session takes a work item nobody holds | Yes | Its needs and the repository's |
| `tj handoff ITEM --to THREAD` | An existing session takes it | Yes | As above |
| `tj handoff --retry` | Opens a waiting handoff's tab again | No | It was checked when first made; cancel it and hand off again to recheck |
| The new session's own start, `tj claude` or `tj codex --handoff` | Takes the handed-off work | No | It was checked at the handoff |
| `tj claude`, `tj codex`, `tj recover` | Opens a session that names no work | No: it shows what is broken | TJ can't tell what the session will do ([open question 1](#11-open-questions)) |
| `watch_pull_request`, `tj register` | Records the finished work's pull request | No | The work is done; refusing would lose the record, not the work |
| `tj item create`, `create_item`, `tj sessions link` | Creates or links a work item | No | Nothing starts |

- **The check runs before the handoff is recorded,** so a refused handoff records nothing and opens no tab.
- **ITEM is a work item** when it reads as one where the repository keeps its work items, such as `#546` or its URL, or when it is a name TJ's handoff records hold with a work item linked, which is then checked. Any other text is a task.
- **Several trackers.** The check reads broken work items from every tracker `.tjentic/tracker.toml` lists, `create = "deny"` ones too. A `#N` is read in the default tracker; with several and no default it is refused, naming them, and a URL names its own.

### 4.6 A person allows one start

TJ records each refused start in its database with an ID, the worktree, the work, and the work items that blocked it:

```text
tj: TJ won't start #546 (P2): it needs review, which #374 (P1) says is broken.
Work on #374 starts as usual. To allow this one start, a person runs
`tj priority allow 3f2a9c1e` in their own terminal, outside any session.
```

`tj priority allow [ID]` takes the ID, or its first 8 or more characters, or asks which with none. It refuses when it runs:

- **inside a session:** Claude Code and Codex set variables in every command they run (`CLAUDE_CODE_SESSION_ID`, `CLAUDECODE`, `CODEX_THREAD_ID`), which `tj handoff` already reads;
- **under one:** when a parent process is the `tj` running an open session, matched by the process ID and start time TJ's database records, as `tj` already does to know a new session is its own. This catches `env -u CLAUDECODE tj …`;
- **without a terminal:** it shows why the start was refused and asks for the blocking work item's number, so `yes | tj …` or an agent's tool gets no prompt.

Then it records who allowed it, as the computer's account and name, and when:

- the next handoff of the same work in the same worktree uses the go-ahead, in the same database write that records the handoff;
- repeating a waiting handoff is checked like a new one, and when a go-ahead lets it through, the write that reopens its tab uses the go-ahead, so one yes never covers two starts;
- it covers only the work items that blocked the start then, so a new one blocks again;
- each later start is refused again.

**What this can't do.** Agents run as your account, so an agent that means to can get round the checks:

- it can detach from its session (`setsid`), fake a terminal (`script`), write TJ's database, rebuild `tj`, or edit work items with your `gh`;
- TJ stops an agent that runs `tj priority allow` from its session, which is the mistake TJ can see;
- for the same reason `tj item edit` and `create_item` refuse, inside or under a session, to lower an open work item's priority or remove its `broken` mark: a person does that in their own terminal, under the checks above. Step 2 adds this with the checks;
- stopping a deliberate forgery needs a channel the agent's shell can't reach: TJ's own view taking your keystrokes ([core step 9](../core.md#69-step-9-tjs-own-view-for-your-main-claude-conversation)), or TJ's GitHub App, whose key agents never hold ([#192](https://github.com/tjentic/tjentic/issues/192)).

The [plan](../../plans/migration/PLAN.md) records the gap beside the review status's, as [open question 3](#11-open-questions) decided.

### 4.7 What a session and `tj priority` show

When `tj claude`, `tj codex` or `tj recover` opens a session, a handed-off one too, TJ reads what is broken before the client starts:

- it prints it in the terminal, and adds it to the instructions TJ gives the model before the first prompt;
- the instructions add the searches in [4.2](#42-where-github-and-azure-boards-keep-them), and say that TJ refuses the starts in [4.5](#45-every-command-that-starts-or-takes-work);
- a repository with no parts and no other repositories reads nothing, so it costs nothing.

`tj priority` prints the same, with what TJ couldn't check and the refused starts waiting for a person:

```text
Broken
  #374     P1  affects review  Re-reviews never settle
           Every change here needs review: all work below P1 waits, except on #374.
  tj:#612  P2  affects pins    Pins stop moving
           Waiting: #551 (P3)
Marked broken, but missing fields
  #380     missing: priority, done when
Couldn't check
  tjentic/marketplace: GitHub couldn't be reached
Waiting for a person
  3f2a9c1e  #546, blocked by #374, refused 14:02
```

What waits on a part is every start, when the repository's `needs` names it. Otherwise it is each open, lower-priority work item that needs it, at most ten a part. The session's instructions are cut the same way, since Codex's must fit its command line.

### 4.8 Other repositories

- **Their settings.** For each repository under `[other-repositories]`, TJ reads its `.tjentic/config.toml` and `.tjentic/tracker.toml` from its main branch, through `gh api repos/O/R/contents/PATH`, then its work items.
- **What they block.** A `REPO:PART` must be one of that repository's parts. Its broken work items block work here that needs `REPO:PART`, as in [4.4](#44-the-rule).
- **Only those named.** The repositories another repository names don't count here, so a chain or a loop reads each repository once.
- **On GitHub.** TJ reads their settings through GitHub. Their work items may be in GitHub Issues or Azure Boards.

### 4.9 When GitHub or Azure Boards can't be reached

Every read the check makes can fail: the work's own work item, the broken ones here or in another repository, or another repository's settings. Each failure becomes one line, and the work starts:

```text
tj: couldn't check priorities in tjentic/marketplace: GitHub couldn't be reached. The start goes ahead.
```

- **TJ refuses only on what it read.**
- **A wrong reference isn't an outage.** When the tracker says the work's own work item doesn't exist or may not be read, the start is refused, naming it. Only an unreachable tracker starts with the warning.
- **Another repository's part.** A `REPO:PART` whose repository no longer lists it, or whose settings can't be read, is a warning line at a handoff, never a refusal. Creating a work item that needs it is refused only when that repository's parts were read and don't list it.
- **This repository's own settings** that don't parse refuse the start with the error, as `tj review` does: they are a local mistake, not an outage.
- **Read-only places.** Work items in a place where TJ may not create them (`create = "deny"`) are still read.

### 4.10 Work items without the fields

A work item that lacks a field, or has one TJ doesn't accept, such as an unlisted part, is **incomplete**. TJ shows its number, whether it is open, its title and what is missing, and never treats it as an error.

- **They block nothing,** even marked `broken`, since they have no priority to compare. `tj priority` lists such broken ones so a person can fix them.
- **As work,** they count as lower than P3, and need only what every change needs.
- **`tj item edit REF`** with every field completes one, keeping its old text under Details. That is how #374 and the other open work items get theirs.

### 4.11 Findings `tj review` files

`tj review` files findings outside the change as work items, through the same code, so each needs every field:

- **Type:** Bug for a defect, Task otherwise. **Priority:** P2 for a finding of severity `MEDIUM`, P3 for `LOW`; only those are filed, since more serious findings block the pull request.
- **Affects:** the part the reviewer names, which its answer must now give, from the parts on the base branch. Not broken. **Needs:** none.
- **Several findings on one file and rule** share one work item, as today: it is a Bug if any is a defect, takes the highest of their priorities, and affects every part they name.
- **Description:** the summary and consequence as the problem, "A review no longer reports this at FILE" as done when, and today's text, with the word TJ finds the work item again by, as details.
- **No parts listed.** A base branch that lists no parts files nothing, and the review's comment says so, as the [review gate's D19](../review-gate/design.md#3-decisions) does for any filing failure.

### 4.12 The work item's design

A work item's design is the path of one file in its repository, such as `designs/priority/design.md`. TJ doesn't know what a design is: it carries the file the work item names. Whether a work item needs one, and how it is written and accepted, stays the selected standards' business ([vision §5](../../VISION.md#5-how-work-happens)).

- **Recording it.** `tj item create --design PATH`, `create_item`'s `design`, or later `tj item edit REF --design PATH`, usually once the design's pull request merges. `--design none` removes it.
- **What is checked.** The path is relative, has no `..`, and names a file on the main branch, so a design still in a pull request can't be recorded.
- **"Accepted".** TJ can't see a person accept a design, since it keeps no record of design stages: being on the main branch stands in. Here a design merges only after Tommy's yes, which TJ doesn't check. Anyone may record one through TJ ([open question 4](#11-open-questions)).

**In a handoff.** After the check, TJ reads the design from the main branch and keeps its path and text with the handoff. When the new session starts, TJ adds the text to its instructions, after the repository's standards, headed "The design for #602, designs/priority/design.md":

- **Claude Code** gets it in the instructions file TJ passes with `--append-system-prompt-file`, which has no length limit of its own.
- **Codex** gets it in its developer instructions, which go on its command line until [core step 3](../core.md#63-step-3-codex-driver-and-relay)'s connection to Codex passes them another way.
  - Until then, a design too long for the command line (32,766 characters on Windows, 128 KiB an argument on Linux) refuses the handoff. Since a Codex session can't hand off to Claude, the refusal says a person runs the handoff with `--host claude` in their own terminal.
  - This repository's designs run from 10 to 250 KB, so on Windows only the smallest would fit. The plan records the gap.
- **A missing design.** A recorded path missing on the main branch refuses the handoff, naming it; `tj item edit` fixes it. A work item that can't be read starts with [4.9](#49-when-github-or-azure-boards-cant-be-reached)'s warning, without its design.
- **A reopened session** that holds the work item, through `tj claude`, `tj codex` or `tj recover`, reads the kept path again from the main branch. A design now missing, or too long for Codex, opens the session without it and prints a warning naming the path: reopening is never refused for a design.
- **Moving or deleting a design.** The pull request that moves or deletes one first finds the open work items that record it, with the search in [4.2](#42-where-github-and-azure-boards-keep-them), and points each at the new path or runs `tj item edit REF --design none`. This design's last step does so.

**In delegation.** When TJ starts a subagent itself, through its own subagent tool, `delegate`, the subagent's instructions carry the design of the work item its session holds. Claude's own `Agent` subagents get it now, in the subagent instructions file TJ already passes with `--append-subagent-system-prompt-file`. Codex's `spawn_agent` subagents start without it until TJ's tool replaces them in [core step 5](../core.md#65-step-5-delegation-on-codex-and-tj-open), and the plan adds the case to that step.

**In review.** `tj review`'s second pass, where a reviewer model checks the change against the repository's standards, also checks it against the design of each work item the pull request is for:

- **Which work items.** Those the pull request's description names after a closing keyword, such as `Closes #602` or `Fixes AB#42`, read from the description itself, so every machine reads the same list, and a pull request into a branch other than the default, where GitHub links no closing keyword, is covered too. TJ's database is not read for them.
- **From the base branch.** Each design is read at the pull request's base, as the review's settings are, so a pull request can't change what it is checked against. An edit to the design is reviewed as part of the change.
- **A new kind of finding.** The reviewer gets each design's text, and can report `design`: where the change departs from the design, naming its section. Severity follows the review's own rules, so a serious departure blocks.
- **When it can't check.** A design missing at the base, or a work item that can't be read, ends the review in `error`, as an unread file does. A pull request whose work items record no design is reviewed as today, and the comment says no design was checked.

**What TJ can't enforce here:**

- that a design was accepted, beyond its being on the main branch;
- that a work item which needs a design records one;
- the design reaching a Codex subagent the client starts itself before core step 5, or work typed into an open session ([open question 1](#11-open-questions));
- a Codex handoff of a long design before core step 3: it is refused rather than sent without the design;
- that the agent follows it: TJ puts it in front of the agent, and the review reports departures.

### 4.13 In the code

There is one `Item` type in `domain::item`. A draft is a work item not yet sent. Each field is a checked type, parsed where the command and the tool take their input, so a work item without its fields can't be built:

| Field | Type |
| --- | --- |
| Title | `Title` (exists) |
| Type | `Kind`: `Bug`, `Task`, `Feature` |
| Priority | `priority::Priority`: `P1` > `P2` > `P3` |
| Affects | `part::Affects`: one or more parts of this repository, and whether they are broken |
| Needs | `part::Needs`: parts here or another repository's, possibly none |
| Problem, done when, design, details | `Description`: `Problem`, `DoneWhen`, optional `Design`, optional `Details` |
| Where it is | `State`: `Unsent`, `Open(Created)` or `Closed(Created)`; `Created` (exists) holds the number and URL |

- **`Item::new`** takes those values and returns an `Unsent` work item. It reads nothing and can't fail: each rule is in its value's constructor.
- **`Item::submit(self, requests, tracker, placement, request_id, clock)`** is today's `service::create`, moved onto the work item. It records the request before contacting GitHub or Azure Boards, and returns the work item `Open`.
- **`Placement`** holds what creating needs besides the work item: the fields the settings declare, and the parent. They stay off `Item`. Step 2's read of the work's own work item returns its parent beside it, for [4.4](#44-the-rule).
- **The request's identity** is derived as now, from where it goes, every field and the placement. The same command repeats the same request.
- **`Step::Link` becomes `Step::Finish`,** which every request now passes: read back, add dropped fields, link the parent.
- **Reading** a work item returns `Found::Complete(Item)` or `Found::Incomplete(Incomplete)`.
- **Typed values only.** Every field, setting and reply is parsed into its own type where it enters TJ: the command line, the `create_item` tool, the settings files, GitHub's and Azure's replies and the database. No field is a string the code reads again later. Tommy's condition, 20 Dec 2026.
- **One interface for every work-item system.** GitHub Issues and Azure Boards are each an adapter behind the `Tracker` port. `Item`, its values and the rule know nothing of either: an adapter maps each field to its system's own type, priority, labels or tags and description. Another system, such as Jira, is added as one more adapter and one more entry kind in `.tjentic/tracker.toml`. Tommy's condition, 20 Dec 2026.
- **`domain::item::handoff::Item`,** TJ's local record of who holds a piece of work, is renamed `handoff::Work`, since it may name a task with no work item. Its database table keeps its name.

**Requests an earlier build recorded.** Their stored drafts lack the new fields, so no `Item` can be rebuilt from them, and nothing converts them:

- the new columns change the database's layout, so the first run starts a new database and keeps the old one as a copy, as TJ does whenever its layout changes;
- an unfinished request is finished with the earlier build before installing, or checked by hand ([rolling it out](#8-rolling-it-out));
- a repeated old command is a new request, with a new identity, and needs every field like any other.

---

## 5. Decisions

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
| An agent forges a go-ahead, or removes a broken mark or lowers a priority with `gh` | Accepted until TJ's own view or App ([4.6](#46-a-person-allows-one-start)); the plan records it. The check stops mistakes. |
| One broad broken work item stops too much | Only lower-priority work waits, and a fault per part goes in its own work item. A person allows a start or removes the mark. |
| A repository lists no parts and can't create work items | The refusal says to add `parts`. [Rolling it out](#8-rolling-it-out) adds them where TJ files work items. |
| GitHub silently drops a value TJ sent | The checks refuse without push access or the field. Reading back adds what is missing, or leaves the request open to retry. |
| An Azure DevOps Server can't store Markdown | Azure refuses the work item, so nothing half-filled is created. The plan records the gap. |
| The Priority field is hidden from some readers (`tjentic`'s is for organisation members only) | Their work items read as incomplete and block nothing. Accepted: Tommy reads as a member. |
| Every handoff reads GitHub or Azure Boards | Two or three reads, which a Ctrl-C stops. A repository with no parts and no other repositories reads nothing. |
| Work starts in an open session, unchecked | The session shows what is broken first ([open question 1](#11-open-questions)). |
| An old request is lost when the database starts again | [Rolling it out](#8-rolling-it-out) finishes pending requests first; the copy stays. |
| An owner's Priority field still has words, as `tjentic`'s does | The checks refuse creating work items until its options are `P1`, `P2` and `P3`, and existing values read as incomplete. [Rolling it out](#8-rolling-it-out) renames `tjentic`'s first. |
| A large design fills the new session's context | Accepted: the requirement is that the agent has it. How long a design is stays the standards' business. |
| A Codex session can't take a long design before core step 3 | The handoff is refused, saying a person hands it to Claude from their own terminal; the plan records the gap. |
| The main branch is this clone's, not GitHub's | An unpushed commit to the local main branch counts, as it does for plugins, and a merge not yet fetched isn't seen until `git fetch`. Accepted: the check stops mistakes, and the refusal says to fetch. |
| A design is moved or deleted while work items record it | The pull request that does so updates them first ([4.12](#412-the-work-items-design)). One it misses refuses its handoffs, naming the path, until `tj item edit` fixes it. |
| An agent records a design nobody accepted | Only a file on the main branch can be recorded. Accepted: anyone may record one through TJ ([open question 4](#11-open-questions)). |

---

## 7. The tests

Integration tests in `tests/it` use the fake `gh` and Azure server they use today, and a temporary database. A terminal case drives `tj` through `tmux`, as `processes.rs` does. Native cases use a disposable repository.

| Done when | Passes when | Where |
| --- | --- | --- |
| 1. Missing fields refused | `tj item create` without `--priority` names `--priority`, and nothing is recorded. `--priority urgent` and `--priority P4` name P1, P2 and P3. `create_item` without `affects` names `affects`, and an unlisted part names the listed ones. A repository with no `parts` is refused. | Unit tests for each value, `items.rs`, `mcp.rs` |
| 2. A broken part refuses | With #374 P1, broken, affecting `items`: `tj handoff '#546' --next`, P2 and needing `items`, exits non-zero naming #374, records no handoff and opens no tab. `--to` is refused the same way. | Unit tests for the rule, `handoff.rs` |
| 3. Others start | #550, needing only `ci`, starts, and so does `tj handoff '#374' --next`, and `#700`, a P2 sub-issue of #374 needing `items`. Equal priority starts. A typo, `#5460`, which the tracker says doesn't exist, is refused. | Unit tests, `handoff.rs` |
| 4. A person allows one | `tj priority allow ID` in tmux, answered `374`, records the account and computer. The repeated handoff starts, and the next is refused. With `CLAUDECODE=1`, under a recorded session's process, or with piped input, it is refused and records nothing. | `priority.rs`, `processes.rs` |
| 5. Closed or unmarked | With #374 closed, or its `broken` label removed, the handoff starts. | `handoff.rs` |
| 6. Sessions show it | A fake Claude's instructions file and a fake Codex's developer instructions hold #374 and the searches, and the terminal printed it before the client started. | `launch.rs` |
| 7. Other repositories | With `[other-repositories] tj` served by the fake `gh`, `tj:#612`, broken and affecting `review`, refuses work here that needs `tj:review`. | `handoff.rs` |
| 8. Unreachable | With the fake `gh` failing, the handoff starts, exits 0 and prints the "couldn't check" line. | `handoff.rs` |
| 9. The same fields, searchable | The issue the fake `gh` receives has the type, the Priority value `P2`, labels and sections; Azure's has the type, Priority 2, tags and the Markdown format. An owner's field without `P1` to `P3` is refused before anything is recorded, and Azure's Priority 4 reads as incomplete. Natively, `gh issue list --label affects:PART` and the type and field search find the new issue. | `github.rs`, `azure.rs`, native `items.rs` |
| 10. The design comes with the work item | `--design` naming a file only on a branch is refused. With #602 recording a design on the fake main branch, `tj handoff '#602' --next` to Claude puts its text in the fake Claude's instructions file, and to Codex in its developer instructions. A design too long for Codex's command line refuses the handoff, and a missing one names its path. A reopened session holding #602 has it again. `tj review` of a pull request closing #602 gives the reviewer the base branch's design, and a fake reviewer's `design` finding at `HIGH` blocks. | Unit tests for `Design`, `items.rs`, `handoff.rs`, `launch.rs`, `review.rs` |

Unit tests beside the code:

- each value's constructor, and that the request's identity changes with every field;
- reading back adds a dropped label, and a stored request restores to the same work item;
- a description read back gives the same sections, a heading inside a code block is not a section, and a `## Design` heading inside the details stays details;
- an incomplete work item lists each gap, a go-ahead doesn't cover a new blocking work item, and a repeated waiting handoff uses the go-ahead it starts with.

---

## 8. Rolling it out

1. **Before installing step 1,** finish any unfinished request to create a work item with the current build (`tj item resolve`). Step 1 changes the database's layout, so TJ starts a new one.
   - Old requests stay only in the copy TJ keeps. Their drafts lack the new fields, so nothing converts them; a repeated old command is a new request, checked like any other.
   - Steps 2 and 5 change the layout again, for the table of refused starts and the design kept with each handoff, so each starts a new database too. Before each merges, as before step 1: resolve every unfinished creation, and let open pull-request waits and waiting handoffs finish, since the new database doesn't have them; TJ keeps the old one as a copy. That is the project's rule while the database's layout is in development ([`AGENTS.md`](../../AGENTS.md#verify-a-contribution)).
2. **Rename `tjentic`'s Priority options** to `P1`, `P2` and `P3` and remove the fourth, as the organisation's owner, before step 1 merges. No issue had a value on 20 Dec 2026. Any other owner whose repositories create work items does the same, or uses `priority = "labels"`.
3. **Merge step 1** with this repository's `parts` and `needs`. Add `parts` to every repository that creates work items or files review findings, and the `types` table to any Azure Boards entry.
4. **Complete the open work items that matter** with `tj item edit`, #374 first, and record each accepted design on its work item.
5. **Merge steps 2 to 5 in order.** Each reaches every installed `tj` through its self-update. Add `[other-repositories] tj = "tjentic/tjentic"` and `"tj:review"` to `needs` where other repositories need TJ's review.

**Going back:** first revert what step 1 added to `.tjentic/tracker.toml`, `priority` and `types`, putting `work_item_type` back: earlier builds refuse keys they don't know there, and step 1 refuses `work_item_type`, so no Azure Boards entry suits both. `parts` and `needs` in `.tjentic/config.toml` can stay, since earlier builds read only its `[review]` table. Then install the earlier build pinned to its commit and restore the database copy, as [the session docs](../../docs/sessions/README.md#keep-tjentic-current) say. The labels and fields written stay, and earlier builds ignore them.

**A machine not yet updated** refuses the new tracker settings the same way, so a repository adds them only once its machines run step 1's build. `tj` updates itself from `main` when a session starts.

---

## 9. Delivery

Each step is its own pull request into `main`, in this order, linking this design and updating the docs named. The last deletes this design and its requirements.

| Step | Ships | Done when | Docs | State |
| --- | --- | --- | --- | --- |
| This design | The design, and the requirements' additions of 19 and 20 Dec 2026 | Tommy's acceptance | — | [#603](https://github.com/tjentic/tjentic/pull/603), accepted |
| 1. The fields | `Item` and `State`, P1 to P3, `Design`, `handoff::Work`, `parts` and `needs`, `tj item create`, `edit` and `show`, `create_item`, writing and reading the fields in GitHub and Azure Boards, reading back, review's filing | 1, 9 | `docs/items/README.md`, `azure.md`, `docs/workflows/README.md` | Not started |
| 2. The check | The rule, `tj handoff`'s check, `tj priority` and `tj priority allow`, the table of refused starts, the plan's gap | 2, 3, 4, 5, 8 | `docs/workflows/README.md`, `docs/architecture/README.md` | After step 1 |
| 3. Sessions show it | The lines a session prints and its instructions | 6 | `docs/sessions/README.md` | After step 2 |
| 4. Other repositories | `[other-repositories]`, reading another repository's settings | 7 | `docs/workflows/README.md` | After step 2 |
| 5. The design comes with the work item | The design kept with a handoff, the new and reopened session's instructions and Claude's subagent instructions, `tj review`'s work items and the design in its second pass, the plan's cases for core steps 3 and 5 | 10 | `docs/workflows/README.md` (handoff and review), `docs/sessions/README.md` | After step 2 |

---

## 10. Rust design checklist

| Decision | Answer |
| --- | --- |
| Crates | The existing package `tj` |
| Modules | `domain::item` holds `Item`, `State`, `Kind`, `Description` with `Problem`, `DoneWhen`, `Design` and `Details`, `Placement`, `Found` and `Incomplete`. `domain::item::description` writes and reads the Markdown sections. `domain::item::service` holds `Item::submit` and `resolve`. `domain::item::handoff`'s handoff keeps the design's path and text. `domain::part` holds `Part`, `Name`, `ShortName`, `Parts`, `Affects` and `Needs`. `domain::priority` holds `Priority`, `Work`, `Blocker`, `Unchecked`, `Verdict`, `Refusal`, `Person`, the `Refusals` port and `service::admit` and `allow`. `domain::review::Kind` gains `Design`, and `headless::claude::brief::Brief` the work items' designs. `project::parts` reads `parts`, `needs` and `[other-repositories]`; `project` gains choosing where to read work items. `github::issues` and `azure` gain the fields; `github::files` reads another repository's committed file. `cli::priority` is new, and `cli::review` finds the pull request's work items. `handoff::Item` becomes `handoff::Work`. |
| Visibility | As the crate does: library items the binary uses are `pub`, the rest `pub(crate)` or private |
| Wiring | `cli::handoff` reads the main branch's settings, builds the GitHub and Azure Boards adapters here and in other repositories, and passes them, the database as `Refusals`, and the clock to `priority::service::admit`. `cli::priority` checks the caller, the processes and the terminal, then builds `Person` and calls `allow`. `cli::launch` passes what is broken and the design to both clients' instructions. |
| Names | `Item` is the domain's work item, the module's own name. TJ's local record of who holds work is `handoff::Work`, since it may name a task with no work item. `Found` is what reading a work item gives. `Placement` is where a new work item goes. `Parts` is a repository's list of parts, and `ShortName` the name it gives another repository. |
| Values | `Kind` and `Priority` parse from fixed names, `Priority` only from `P1`, `P2` and `P3` (`KindError`, `PriorityError`). `Problem` needs visible text (`ProblemError`). `DoneWhen` needs at least one line, each one line of visible text (`DoneWhenError`). `Design` is a relative path without `..` (`DesignError`); that it names a file on the main branch is checked where the file is read. `part::Name` and `ShortName` are bounded names, not `none` (`NameError`). `Part` is built only through `Parts::part`, which refuses an unlisted part or unknown short name (`PartError`). `Affects` needs at least one part, all of this repository (`AffectsError`). `Placement` keeps `DuplicateFieldError`. |
| Entities | `Item`: identified by its `Created` number once sent, and before that by its request. `Request`: `TypedUuid<Request>`, as now. `Refusal`: `TypedUuid<Refusal>`, assigned before the database sees it. |
| Aggregates | `Request` owns its unsent `Item` and `Placement`. `Refusal` owns its go-ahead and its use, and changes only through its methods. |
| State | `item::State`: `Unsent`, then `Open(Created)` through `submit`'s request; a work item read back is `Open` or `Closed`. `Refusal`: `Refused`, `Allowed { by, at }`, `Used { transfer, at }`, through `allow` and `use_for`, each returning a result. |
| Behaviour | `Item::new`, `Item::submit`, `Item::priority`, `Item::blocks(&Work)`, `Description::render` and `Description::read`, `Parts::part`, `Needs::with` (the repository's), `Refusal::covers(&[Blocker])`. Free functions: `priority::service::admit`, with no single receiver, and `item::service::resolve`, which acts on a recorded request. |
| Events | None: a go-ahead is read by the next handoff, not published |
| Ports | `Tracker` gains `read`, `open(Filter)` (broken, or needing a part) and `edit`, and its methods take `&Item`. `Requests` is unchanged. `Refusals` is TJ's database. The design is read through the same reader as the main branch's settings, and the review's work items through its `Forge`. None exists only to be mocked. The clock is passed in. |
| Wire and row types | `github::issues` reads `type`, `labels` and `issue_field_values`, and `github::fields` the owner's issue fields. `azure` reads `System.Tags`, the Priority field, `System.WorkItemType` and `multilineFieldsFormat`. `project::parts` owns the TOML tables, `cli::mcp` its arguments. Each converts with `TryFrom` at the edge; no domain type derives serde. |
| Storage | Diesel on SQLite. `item_requests` replaces `description` with the work item's columns, and a new `refusals` table holds each refused start, go-ahead and use. In step 5 the handoff's table gains the design's path and text. The handoff and the go-ahead's use are written in one transaction. The migrations' baseline is regenerated, so the database starts again as [8](#8-rolling-it-out) says. Rows restore through `Request::restore` and `Refusal::restore`. Failures map to `StoreError` as now. |
| Error enums | Each value's own, above. `CheckError` gains `Push`, `Kind { offered }` and `PriorityField { why }`. `ports::ReadError` (not found, denied, unreachable) and `EditError`. `CreateError::Link` becomes `Finish`. `priority::AllowError` (unknown, already allowed, used). `cli::priority`'s `PersonError` (in a session, under a session, no terminal, declined). The handoff's `DesignError` (missing on the main branch, too long for Codex's command line). An unreachable GitHub or Azure Boards is an `Unchecked` warning, not an error. |
| Panics | None beyond `expect` on states the transitions rule out, as `Sending` does today |
| Crates compared | **Markdown sections:** `pulldown-cmark` 0.13.6 (30 Oct 2026, 2,397 dependents), chosen, default features off; `comrak` 1.4.0 (9 Dec 2026, 365), a full syntax tree TJ doesn't need; `markdown` 1.0.0 (Apr 2025, 259); a line scan, which reads a heading inside a code block as a section. **The account and computer:** `sysinfo` 0.40, already a dependency, with its `user` feature; `whoami` 2.1.3 (Aug 2026, 514), a new crate. **Parent processes:** `sysinfo`, as `runs_under` uses it. **A terminal:** the standard library's `IsTerminal`. |
| Tests | [Section 7](#7-the-tests): unit tests beside the values, the rule, `Description` and `Refusal`; integration tests in `items.rs`, `mcp.rs`, `github.rs`, `azure.rs`, `launch.rs`, `review.rs`, a new `handoff.rs` and `priority.rs`; native `items.rs` |
| Toolchain | `pulldown-cmark` added, and `sysinfo`'s `user` feature. No change to the edition, the pin, the features or the checks. No `unsafe`. |

---

## 11. Open questions

- [x] **1. Should a session that names no work be refused while a part every change needs is broken?** (owner: Tommy) TJ can't see work typed into a session, so today only handoffs are checked. Refusing `tj claude` unless it names a work item (`tj claude '#374'`) would check every start, but would block opening a session to read or answer anything. *Decided by Tommy, 20 Dec 2026, as recommended:* no; show what is broken (Done when 6), and revisit when TJ's own view sees the first prompt.
- [x] **2. Does a sub-issue of the broken work item count as work on it?** (owner: Tommy) GitHub and Azure Boards record the parent, so it needs no judgement. *Decided by Tommy, 20 Dec 2026, as recommended:* yes, direct sub-issues only, so a fix split into sub-issues isn't stopped by its own parent.
- [x] **3. Is "stops mistakes, not forgery" enough for "only a person allows" until TJ's own view or App?** (owner: Tommy) It is the line the review gate holds today. *Decided by Tommy, 20 Dec 2026, as recommended:* accept it, and the plan records the gap with the review status's.
- [x] **4. May only a person record a work item's design?** (owner: Tommy) Requiring `tj priority allow`'s check would make "accepted" mean a person said so. But TJ would then keep a design stage again, which you withdrew on 12 Dec 2026 ([vision §5](../../VISION.md#5-how-work-happens)), and you would run a command for each design. *Decided by Tommy, 20 Dec 2026, as recommended:* no; anyone records it through TJ, and only a file on the main branch can be recorded.

---

## 12. Glossary

| Word | Meaning |
| --- | --- |
| Affects | The parts a work item breaks or changes: its blast radius |
| Blocks | An open work item, with all its fields and marked broken, blocks work of lower priority that needs a part it affects |
| Broken | A work item's mark that the parts it affects are broken now |
| Design | The file a work item names in its `## Design` section, read from the main branch and given to whoever picks the work item up |
| Go-ahead | A person's permission for one refused start |
| Incomplete | A work item missing a field TJ needs: readable, but never blocking |
| Needs | The parts a work item depends on, plus what every change in the repository needs |
| Other repository | A repository whose broken parts can stop work here, named in `[other-repositories]` |
| Part | A named piece of a repository, listed in its `parts` |
| Priority | P1, P2 or P3, as the [requirements](requirements.md#7-open-questions) define them |
| Work item | A GitHub issue or an Azure Boards work item |

Status: Accepted by Tommy, 20 Dec 2026. Not verified, since nothing is built:

- whether GitHub creates a missing label when an issue uses it (TJ creates it either way);
- a personal account's issue fields, which need the `read:user` scope this `gh` login lacks;
- Azure's Markdown descriptions on Azure DevOps Server, and that `CONTAINS` on `System.Tags` matches whole tags;
- that GitHub's search finds a path quoted in an issue's description, and that `codex resume` with `-c developer_instructions` gives the resumed session the new text.

The code was read on 19 and 20 Dec 2026 at `bedadf24`.

Sources, read 19 Dec 2026: [the requirements](requirements.md), [`VISION.md`](../../VISION.md), [`AGENTS.md`](../../AGENTS.md), the [review gate design](../review-gate/design.md), the [core design](../core.md)'s step 3 and open questions, [`docs/items`](../../docs/items/README.md), [`docs/workflows`](../../docs/workflows/README.md), [`docs/sessions`](../../docs/sessions/README.md), [`docs/architecture`](../../docs/architecture/README.md); `src/domain/item.rs` and its `ports`, `service` and `handoff`, `src/domain/session.rs` (`Caller`), `src/domain/tracker.rs`, `src/cli/items.rs`, `handoff.rs`, `launch.rs` and `mcp.rs`, `src/github/issues.rs`, `src/azure.rs`, `src/project.rs`, `src/github/pull/filing.rs`, `src/headless.rs`, `src/sqlite/schema.rs`; on 20 Dec 2026, `src/claude.rs`'s instructions file, `src/codex/driver.rs` and `instructions.rs`, `src/headless/claude/brief.rs`, `src/domain/review.rs`, the core design's steps 3, 5 and 7, the [plan](../../plans/migration/PLAN.md)'s withdrawn design guarantee, and Codex's config at `rust-v0.172.0`; GitHub's API for `tjentic`'s issue types and fields and a personal repository's issue types, read with `gh`; GitHub's docs for [issue field values](https://docs.github.com/en/rest/issues/issue-field-values), [creating issues](https://docs.github.com/en/rest/issues/issues#create-an-issue), [issue fields](https://docs.github.com/en/issues/tracking-your-work-with-issues/using-issues/adding-and-managing-issue-fields) and [filtering issues](https://docs.github.com/en/issues/tracking-your-work-with-issues/using-issues/filtering-and-searching-issues-and-pull-requests); Microsoft's [Markdown for work items](https://devblogs.microsoft.com/devops/markdown-support-arrives-for-work-items/); crates.io for the crates compared.
