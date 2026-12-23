# Design: the check before work starts

| Fact | Value |
| --- | --- |
| Status | Proposed, 23 Dec 2026. Tommy accepts the high-level design: this table, "In 30 seconds" and [section 1](#1-does-tj-start-the-work). |
| Level | Full ([requirements](requirements.md#6-blast-radius-and-level)) |
| Requirements | [What comes first](requirements.md), accepted by Tommy on 19 and 20 Dec 2026. This page links them and doesn't repeat them. |
| Work item | [#602](https://github.com/tjentic/tjentic/issues/602) |
| Scope | Step 2, the check: [done when](requirements.md#5-done-when) 2, 3, 4, 5 and 8, and [goals](requirements.md#2-goals) 2 to 5 |
| Builds on | Step 1, the fields, as [`docs/items`](../../docs/items/README.md) describes them, and the [decisions](https://github.com/tjentic/tjentic/blob/870764a6/designs/priority/design.md#5-decisions) Tommy accepted on 20 Dec 2026: section 1 restates D4, D7, D8, D9 and D11 |
| Code read | `main` at `ed58633e`, 23 Dec 2026 |

### In 30 seconds

- **`tj handoff` checks before it starts work.** It refuses work that needs a part of the repository, such as its review, that a more important open work item says is broken. It names that work item.
- **A handoff says which work item it is for with `--item`.** Without one it still works, as a task: it needs what every change in the repository needs, and counts below every priority.
- **The fix always starts.** So do its direct sub-issues, and work of the same or a higher priority. When the work items can't be read, work starts with a warning.
- **A person allows one refused start** with `tj priority allow`, in their own terminal. `tj priority` lists what is broken, what was refused and who allowed what.
- **The limit.** This stops an agent's mistake, not an agent that sets out to get round it. Tommy's rule of 23 Dec 2026, that what an agent may not do it can't do, isn't met yet ([section 5](#5-what-an-agent-can-still-do)).

---

## 1. Does TJ start the work?

The words this page uses:

- A **part** is a named piece of a repository. Since step 1, a work item says which parts it **affects** and which it **needs**, and may be marked **broken**.
- **The work** is what one handoff starts: a work item, or a **task**, which has none.
- A broken work item **stops** the work when TJ refuses to start it because of that work item.

```mermaid
---
config:
  markdownAutoWrap: false
  flowchart:
    wrappingWidth: 400
---
flowchart TB
    start(["tj handoff is asked<br>to start work"])
    read{"Could TJ read the work items?"}
    warn["TJ says what it couldn't check"]
    broken{"Does an open work<br>item say a part this<br>work needs is broken?"}
    starts("The work starts")
    higher{"Is that work item's priority<br>higher than this work's?"}
    own{"Is this work on that<br>work item, or on a<br>direct sub-issue of it?"}
    allowed{"Has a person allowed<br>this one start?"}
    refuse("TJ refuses, naming the<br>broken work item and how<br>a person allows the start")

    start --> read
    read -->|"no"| warn
    read -->|"yes"| broken
    warn --> starts
    broken -->|"no"| starts
    broken -->|"yes"| higher
    higher -->|"no"| starts
    higher -->|"yes"| own
    own -->|"yes"| starts
    own -->|"no"| allowed
    allowed -->|"yes"| starts
    allowed -->|"no"| refuse
```

<details>
<summary>Diagram spec</summary>

```toml
kind = "decision-flow"
start = { text = "tj handoff is asked to start work", then = "read" }
questions.read = { text = "Could TJ read the work items?", answers = { no = "warn", yes = "broken" } }
questions.broken = { text = "Does an open work item say a part this work needs is broken?", answers = { no = "starts", yes = "higher" } }
questions.higher = { text = "Is that work item's priority higher than this work's?", answers = { no = "starts", yes = "own" } }
questions.own = { text = "Is this work on that work item, or on a direct sub-issue of it?", answers = { yes = "starts", no = "allowed" } }
questions.allowed = { text = "Has a person allowed this one start?", answers = { yes = "starts", no = "refuse" } }
steps.warn = { text = "TJ says what it couldn't check", then = "starts" }
outcomes.starts = { text = "The work starts" }
outcomes.refuse = { text = "TJ refuses, naming the broken work item and how a person allows the start" }
```

</details>

"Tommy" marks a decision already made, restated here for acceptance. "New" is made by this design. [Section 6](#6-options-considered) has the options behind each.

| # | Decision | Status | Why | What it affects |
| --- | --- | --- | --- | --- |
| 1 | `tj handoff` checks before it records the handoff (D7) | Tommy, 20 Dec | The refusal shows in the tab that asked, and nothing is recorded or opened | Control: what an agent may start |
| 2 | A new option, `--item`, names a handoff's work item. Without it the handoff is a task, and still works | New | Handoffs keep working without a work item (Tommy, 23 Dec), and TJ never guesses one from a task's words | What you see: the new option |
| 3 | A task needs what every change in the repository needs, its `needs` setting, and counts below P3 | New | A task states no fields, and nobody ranked it | Control: a broken part every change needs stops every task |
| 4 | "More important" is a higher priority: P1 over P2 over P3. The same priority starts | New, from Tommy's words of 23 Dec | Priority says which comes first. Equal work can't stop each other both ways | Control |
| 5 | One `broken` mark covers every part a work item affects (D4). That work item and its direct sub-issues start | Tommy, 20 Dec | The fix must be able to start, split or not | Control |
| 6 | TJ reads what is broken at every handoff, from the list of open work items of each tracker the main branch selects | New | A closed work item or a removed mark counts at once, and a list is current where a search lags | Cost: a few requests a handoff, no model request |
| 7 | When a tracker can't be read, the work starts and TJ says so (D11). A work item that doesn't exist is refused | Tommy, 19 Dec; the refusal is new | An outage mustn't stop work. A mistyped reference isn't one | What you see |
| 8 | A person allows one refused start with `tj priority allow`. TJ's database records it and `tj priority` shows it (D9). It covers only the broken work items that refusal named | Tommy, 20 Dec; what it covers is new | One yes is for one start, past the faults the person saw | Shared data: each machine's store starts again, keeping a copy |
| 9 | A person is told from an agent by the clients' variables, the parent processes and a question at a terminal (D8) | Tommy, 20 Dec | TJ can build no channel today that an agent's shell can't reach | It stops mistakes only: Tommy's rule of 23 Dec isn't met ([section 5](#5-what-an-agent-can-still-do)) |
| 10 | In a session, `tj item edit` refuses to take back a broken mark, or the priority or an affected part of a work item marked broken | New | Otherwise TJ's own command lifts every refusal with no person | Control: agents mark, a person takes back |

---

## 2. A worked example

In a repository whose settings say `needs = ["review", "ci"]`, so every change there needs its review and its CI:

1. **An agent files a fault.** `tj item create --title "Re-reviews never settle" --type Bug --priority P1 --affects review --broken --needs ci …` creates #374.
2. **Another agent hands off a rename.** `tj handoff "Rename the parser module" --item '#546' --title "Parser rename" --lane L4 --reason "Specified rename"`. #546 is P2.
   - Every change here needs `review`, and #374 is more important and says it is broken, so TJ refuses. No handoff is recorded and no tab opens.

   ```text
   tj: not started. #546 (P2) needs review, as every change here does, and #374 (P1) says
   review is broken: Re-reviews never settle.
   Work on #374 itself, or on a direct sub-issue of it, starts as usual.
   To start this once anyway, a person runs `tj priority allow 3f2a9c1e` in their own
   terminal, outside any session. Tell them; don't work around it.
   ```

3. **A task is refused too.** `tj handoff "Review the parser change" …` names no work item, so it counts below every priority.
   - The refusal adds: "This handoff names no work item: if it is for one, name it with --item."
4. **The fix starts.** `tj handoff "Stop re-reviews repeating" --item '#374' …` starts, and so does #700, a P3 sub-issue of #374.
   - #560, a P1 work item, starts too: #374 isn't more important than it.
5. **Tommy allows the rename once.** In his own terminal:

   ```text
   $ tj priority allow 3f2a9c1e
   Refused today at 14:02 in /home/tommy/projects/tjentic/tjentic:
     #546 (P2), which needs review
     stopped by #374 (P1), which says review is broken: Re-reviews never settle
   Type 374 to allow this one start: 374
   Allowed. The next handoff of #546 from that folder starts. The one after is checked again.
   ```

   - The agent repeats its handoff and it starts. `tj priority` shows "#546, by tommy@arch at 14:05, used at 14:06".
   - Handing off #551 next is refused.
6. **GitHub can't be reached.** A handoff starts, and prints:

   ```text
   tj: couldn't check what is broken in tjentic/tjentic: GitHub couldn't be reached. The start goes ahead.
   ```

7. **#374's fix merges and #374 closes.** Nothing is refused.

---

## 3. What is inside and outside

| Inside step 2 | Outside it |
| --- | --- |
| The check in `tj handoff`: a new task, an item nobody holds, and `--to` | A session that names no work, `tj claude`, `tj codex` or `tj recover`: not refused (Tommy, 20 Dec). Step 3 shows it what is broken |
| `--item`, and the work item kept with the work | A client's own subagents: they do part of the tab's own work |
| `tj priority` and `tj priority allow` | Other repositories' broken parts: step 4 |
| The refusal in `tj item edit` | The design that comes with a work item: step 5 |
| Refused starts and go-aheads in TJ's database | Estimates, schedules, and guessing a part or a priority ([non-goals](requirements.md#3-non-goals)) |

What it talks to:

| It talks to | How | For |
| --- | --- | --- |
| The main branch | Git, on this machine | The repository's `parts` and `needs` in `.tjentic/config.toml`, and its trackers in `.tjentic/tracker.toml` |
| A tracker: GitHub Issues or Azure Boards | The `Tracker` interface step 1 built, with your own sign-in | The work's own work item, and the open work items marked broken. Step 2 writes nothing there |
| TJ's database | SQLite, as today | Refused starts, go-aheads, and the work item a handoff names |
| The terminal | Standard input and standard error | The question `tj priority allow` asks |

---

## 4. The plan

### 4.1 The rule

What the work has to compare:

| The work | Its priority | The parts it needs |
| --- | --- | --- |
| A work item, named with `--item` | The work item's | The work item's needs, and the repository's `needs` |
| A task | None: below P3 | The repository's `needs` |
| A work item missing a field | The one it has, if it is P1, P2 or P3; otherwise none | The needs it has, and the repository's `needs` |

An open work item stops the work when all four are true:

1. **It has every field and is marked broken.** One missing a field stops nothing, as step 1 decided: `tj priority` lists it so a person can complete it.
2. **A part it affects is one the work needs.**
3. **Its priority is higher than the work's.**
4. **It isn't the work's own work item, nor that work item's parent.**

Why each holds:

- **Only what is written down.** The rule reads the work items and the repository's settings, and nothing else ([goal 3](requirements.md#2-goals)).
- **No deadlock.** Only a higher priority stops. Of two broken work items that need each other's parts, the higher starts, and two of the same priority both start.
- **One mark, every part.** A broken work item says every part it affects is broken (D4), so a fault in one part belongs in a work item of its own.
- **Direct sub-issues only.** A sub-issue's work is work on its parent. A sub-issue of a sub-issue is checked like any other work (Tommy, 20 Dec).
- **Nothing to stop, nothing read.** A repository that lists no parts isn't checked, and work that needs no part reads no tracker.

### 4.2 Naming the work item

```sh
tj handoff "Rename the parser module" --item '#546' --title "Parser rename" --lane L4 --reason "Specified rename"
```

- **What `--item` takes.** A work item as `tj item show` reads one: `#546`, `546`, its URL, or `provider:scope:id`. `tj sessions link` names a work item with an option of the same name.
- **The first argument stays what it is today:** the task's text or, with `--next`, TJ's own name for a piece of work in this folder.
- **Several trackers.** A bare number is read in the default tracker. With several and no default it is refused, naming them; a URL names its own. A reference no listed tracker holds is refused.
- **Kept with the work.** TJ's record of the piece of work keeps the work item, and `tj item status` shows it. A later handoff of the same piece may leave `--item` out, and a piece that has none takes the one a later handoff names.
- **One work item a piece.** A handoff that names another work item for the same piece is refused, naming the first.
- **Agents are told.** The instructions TJ gives every session about `tj handoff` gain `--item`, and a task's refusal names it.

### 4.3 Which commands are checked

| Command | Checked | Why |
| --- | --- | --- |
| `tj handoff TASK`, with or without `--item` | Yes | It starts work |
| `tj handoff NAME --next ACTION`, and with `--to THREAD` | Yes | A session takes over work nobody holds |
| The same handoff run again while it still waits, and `tj handoff --retry` | No | It reopens the tab of a start already checked. Cancel it and hand off again to check again |
| The new session's own start, `tj claude --handoff` or `tj codex --handoff` | No | Checked at the handoff (D7) |
| `tj claude`, `tj codex`, `tj recover` | No | They name no work (Tommy, 20 Dec) |
| `watch_pull_request`, `tj item create`, `create_item`, `tj sessions link` | No | Nothing starts |

The check runs after every refusal `tj handoff` makes today without reading a tracker, such as a missing lane or an item its own session holds, and before the handoff is recorded. It treats a person's handoff and an agent's alike.

### 4.4 What TJ reads

In this order, stopping as soon as the answer is known:

1. **The repository's parts and `needs`,** from the main branch, as step 1 reads them. No parts: the work starts.
2. **The repository's trackers,** every one `.tjentic/tracker.toml` lists on the main branch, those with `create = "deny"` too. None: a task starts, and a handoff that names a work item is refused, as `tj item show` refuses one where no tracker is selected.
3. **The work's own work item,** when `--item` names one: its priority, its needs and its parent. The parent comes in the same reply: GitHub's `parent_issue_url`, or Azure Boards' `System.Parent`.
4. **The open work items marked broken,** from each tracker, unless the work needs no part.
   - **GitHub Issues:** the repository's issue list, filtered to open issues with the label `broken`. One request returns each issue's type, labels and priority, 100 issues at a time. Pull requests in the list are left out.
   - **Azure Boards:** one query for open work items tagged `broken`, of the types the settings map, then one read of their fields.
5. **TJ's database,** for a go-ahead, only when a broken work item stops the work.

Both settings are read from the main branch, not the checkout, so a branch can't loosen its own check.

### 4.5 When TJ can't read

| What fails | What TJ does |
| --- | --- |
| A tracker's list of broken work items: no network, a server error, no sign-in, a request limit, no answer in a minute | The work starts, with one line for that tracker. Broken work items read from another tracker still count |
| The work's own work item, for any of those reasons | The work starts, with one line. TJ can't compare a priority it didn't read |
| The tracker says the work's own work item doesn't exist | Refused, naming it: a mistyped reference isn't an outage. Nothing is recorded |
| This repository's `.tjentic/config.toml` or `tracker.toml` doesn't read | Refused, with the error, as `tj item create` does: it is a local mistake |

- **TJ refuses only on what it read.**
- **One failure per tracker.** Once a tracker fails, TJ asks it nothing more in that handoff, so a tracker that doesn't answer costs one wait of at most a minute.

### 4.6 A refused start and a go-ahead

A **refused start** is TJ's record of one refusal. A **go-ahead** is a person's permission for it.

- **What TJ records when it refuses:** an ID, the folder's worktree, the work (its work item, or the task's text), each broken work item that stopped it with its priority, parts and title, and when.
- **The same work refused again** keeps its record and ID, with the broken work items that stop it now.

`tj priority allow ID` takes the ID or its first eight characters or more. It refuses, recording nothing, when it runs:

- **inside a session:** Claude Code and Codex set variables in every command they run, which `tj` already reads to know who calls it;
- **under a session:** a parent process is the `tj` of a session the database records as open, matched by process ID and start time. This catches the variables being removed;
- **without a terminal,** or when the answer to its question isn't the broken work item's number. With several, it asks for the first it lists.

Then it records who allowed it, as the computer's account and name, and when. That says where and when, not who: an agent runs as the same account ([section 5](#5-what-an-agent-can-still-do)).

What the next handoff of that work, from that worktree, does:

| What stops it now | What happens |
| --- | --- |
| Only broken work items the go-ahead named | It starts. The database write that records the handoff marks the go-ahead used, so one yes never covers two starts |
| A broken work item filed or marked since | Refused again. The record goes back to waiting, with the new list, and the person allows again |
| Nothing | It starts, and the record is removed, its go-ahead unused |

A handoff whose tab failed to open still waits: `tj handoff --retry` opens it again, with no new check. Cancelling it gives its go-ahead up.

### 4.7 What `tj priority` shows

Run in a repository, it reads what [4.4](#44-what-tj-reads) reads, and TJ's database:

```text
Broken
  #374  P1  affects review   Re-reviews never settle
        Every change here needs review: only P1 work, #374 and its direct sub-issues start.
  #391  P3  affects docs     The docs build fails
Marked broken, but missing fields, so they stop nothing
  #380  missing: priority, done when
Couldn't check
  boards: Azure Boards couldn't be reached
Refused, waiting for a person
  3f2a9c1e  #546, stopped by #374, today at 14:02
Allowed
  9c1d07aa  #551, by tommy@arch at 14:05, used at 14:06
```

It lists a refused start only while a broken work item still stops it. Which open work items wait on each part is step 3's, with what a session shows.

### 4.8 Taking back a broken mark

`tj item edit` already changes a work item's fields. Inside or under a session, or without a terminal, it now refuses an edit to an open work item that has every field and is marked broken, when the edit would:

- remove its broken mark (`--broken=false`);
- lower its priority;
- drop a part it affects.

A person runs the same edit in their own terminal, where TJ asks for the work item's number as `tj priority allow` does, or removes the label in GitHub or Azure Boards. Marking a work item broken, raising a priority and adding a part stay open to agents: agents mark while a person can overrule (Tommy, 19 Dec, in the [requirements](requirements.md)' sources).

---

## 5. What an agent can still do

Tommy, 23 Dec 2026, on [#612](https://github.com/tjentic/tjentic/issues/612): "anything that you cant do you shouldnt be able to do by THE INVARIANT, if you can technically do it then tjentic is broken."

**Step 2 doesn't meet that rule for "only a person allows".** An agent runs as your account, with your sign-ins, so step 2 can refuse it only where it uses TJ's own commands as given.

That is what Tommy accepted on 20 Dec as enough for now ([requirements](requirements.md#7-open-questions)). Accepting this design accepts it again, knowing the rule of 23 Dec.

| What an agent does | After step 2 | What would close it |
| --- | --- | --- |
| Runs `tj priority allow` from its session, with or without the session's variables | Refused | Nothing more |
| Runs `tj item edit` from its session to take back a broken mark | Refused | Nothing more |
| Opens a terminal tab of its own and types the answer into it, as Kitty's remote control, `script` or `setsid` allow | Works | The go-ahead given through TJ's own view, which takes your keys ([core step 9](../core.md#69-step-9-tjs-own-view-for-your-main-claude-conversation)), or through TJ's GitHub App, whose key agents never hold ([#192](https://github.com/tjentic/tjentic/issues/192)) |
| Writes TJ's database, or replaces `tj` with a build that doesn't check | Works | The check and its record kept where your account's shell can't write, which the App gives and a local file can't |
| Edits work items with `gh`, `az` or `curl`: removes the mark, lowers the broken work item's priority | Works | TJ counting only changes made through its App |
| Restates its own work through TJ: a higher priority, fewer needs, or a new sub-issue of the broken work item | Works | Nothing in step 2 can: agents state these honestly every day, and TJ judging them is a [non-goal](requirements.md#3-non-goals). The tracker shows the change |
| Commits a change of `needs` to its clone's main branch | Works | Reading the settings from GitHub, not the clone |
| Does the work without `tj handoff`, in its own session or a client's own subagent | Not checked (Tommy, 20 Dec) | Revisited when TJ's own view sees the first prompt |

- **What step 2 gives:** the agent that is refused, shown the command, and runs it itself, is refused again. That is the mistake seen on 23 Dec with the review's tick boxes.
- **What shows a forgery afterwards:** `tj priority` lists every go-ahead with its account, computer and time, so you see one you didn't give.
- **Closing the broken work item isn't in the table.** It lifts the refusal whoever closes it ([done when 5](requirements.md#5-done-when)), so an agent that merges the fix unblocks the work.
- **The gap stays in the [plan](../../plans/migration/PLAN.md#core-rebuild),** beside the review status's, with its acceptance case. The pull request that builds step 2 adds the rows above that the plan lacks.

---

## 6. Options considered

<details>
<summary>How does a handoff say which work item it is for? (decision 2)</summary>

| Option | What happens | Decision |
| --- | --- | --- |
| A new option, `--item REF` | The reference is typed and read before anything is recorded | Chosen |
| Read the first argument as a work item when it looks like one, such as `#546` | A task's wording decides how it is checked, and other text with a colon reads as a reference today | Rejected: the same work would be checked two ways by its spelling |
| Find `#N` in the task's words | "Review the PR for #150" isn't work on #150 | Rejected: a guess ([goal 3](requirements.md#2-goals)) |
| Require a work item for every handoff | Reviews and investigations have none | Rejected: handoffs keep working without one (Tommy, 23 Dec) |

</details>

<details>
<summary>How is a handoff with no work item checked? (decision 3)</summary>

| Option | What happens | Decision |
| --- | --- | --- |
| It needs the repository's `needs`, and counts below P3 | A broken part every change needs stops every task | Chosen: [goal 4](requirements.md#2-goals) gives the repository that list for this |
| Not checked | Leaving `--item` out skips the check | Rejected: #602's fault was ordinary work started while review was broken |
| The same needs, counted as P3 | A P3 fault in a part every change needs stops no task | Rejected: nobody ranked the task. To rank work, give it a work item |
| The handoff states the task's priority or needs | The agent sets the priority that lets it start | Rejected: an agent would allow its own start ([goal 5](requirements.md#2-goals)) |
| It needs every part | Any broken part stops every task | Rejected: "other work starts as usual" ([goal 2](requirements.md#2-goals)) |

</details>

<details>
<summary>What does "more important" mean, and what of equal priority? (decision 4)</summary>

Tommy, 23 Dec: "if its a p2, and it still affects lots of other code, we should work on that over say a p3 ... but the p2 affects something else that needs to be done first".

| Option | What happens | Decision |
| --- | --- | --- |
| A higher priority stops; the same priority starts | A broken P2 stops P3 work that needs its part, and P1 and P2 work goes on | Chosen |
| The same priority stops too | Two broken work items of one priority that need each other's parts stop each other for good | Rejected: neither is "more important" |
| Only P1 stops | A broken P2 stops nothing | Rejected: Tommy's P2 comes before the P3 that needs what it affects |
| Rank by how much it affects, such as how many parts | TJ decides importance by counting | Rejected: the person states importance as the priority. How much it affects already counts: a part every change needs stops every lower start |

</details>

<details>
<summary>Where does TJ read what is broken, and which settings choose the trackers? (decisions 6 and 7)</summary>

| Option | What happens | Decision |
| --- | --- | --- |
| Each tracker's list of open work items marked broken, at every handoff | One request a tracker; a change counts at the next handoff | Chosen |
| GitHub's search | Search is indexed late, so a new mark can be missed, and it has a lower request limit | Rejected |
| A copy in TJ's database that the background runtime refreshes | No request at a handoff, but a closed work item keeps refusing until the next refresh | Rejected for now: [done when 5](requirements.md#5-done-when). Step 3 may add it for what sessions show |
| Every tracker the settings list | A fault filed in a second tracker still stops work | Chosen |
| Only the default tracker | That fault stops nothing | Rejected |
| Settings from the main branch | A branch can't switch its own check off | Chosen, as step 1 reads parts |
| Settings from the checkout, as `tj item create` reads its tracker | Deleting the tracker on a branch skips the check | Rejected |
| A sign-in or request-limit failure refuses the handoff | Work stops on a tracker TJ can't use | Rejected: D11 starts and warns, and such a failure is one |

</details>

<details>
<summary>How does TJ know a direct sub-issue? (decision 5)</summary>

| Option | What happens | Decision |
| --- | --- | --- |
| The parent in the work item's own reply | No extra request. GitHub's reply held `parent_issue_url` for #624 on 23 Dec 2026 | Chosen |
| List each stopping work item's sub-issues | One more request, in pages, for each | Rejected |

</details>

<details>
<summary>What does a go-ahead belong to, and what does it cover? (decision 8)</summary>

| Option | What happens | Decision |
| --- | --- | --- |
| One recorded refused start, and only the broken work items it named | The person sees exactly what they allow | Chosen |
| The work, whatever stops it when the go-ahead is used | An unused yes covers a fault filed later, which the person never saw | Rejected |
| A period, such as an hour | It covers more than one start | Rejected: [done when 4](requirements.md#5-done-when) |
| A comment on the work item | Agents write with the same sign-in, so it proves nothing more | Rejected in D9 |

</details>

<details>
<summary>How is a person told from an agent? (decision 9, D8)</summary>

| Option | What happens | Decision |
| --- | --- | --- |
| The clients' variables, the parent processes and a question at a terminal | An agent that runs the command from its session is refused | Chosen in D8 |
| A desktop dialog | None over SSH, and the database stays writable | Rejected in D8 |
| A PIN | Its hash is in a file the agent can overwrite | Rejected in D8 |
| Claude's `--disallowedTools` | Claude only, and `env tj` gets past it | Rejected in D8 |
| The system's own sign-in question, such as polkit or UAC, writing a record only an administrator can change | The agent can't answer it, but `tj handoff`, which reads the record, is a program the agent can replace | Rejected: it moves the gap, needs a privileged helper on each system, and shows nothing over SSH |
| No way to allow at all | A refused start waits for the fix | Rejected: [done when 4](requirements.md#5-done-when) |

</details>

<details>
<summary>Can TJ's own edit command lift a refusal from a session? (decision 10)</summary>

| Option | What happens | Decision |
| --- | --- | --- |
| In a session, `tj item edit` refuses to take back a broken mark, or the priority or a part of a work item marked broken | A person takes back what an agent marked | Chosen: [done when 5](requirements.md#5-done-when) says a person removes the mark. The first design's detail had the same refusal, outside D1 to D16 |
| `tj item edit` stays open | A refused agent runs `tj item edit '#374' --broken=false`, and the fault stops nothing in any session | Rejected: a mistake TJ can see and prevent |
| Also refuse raising the work's own priority, dropping its needs or filing a sub-issue | Agents can't state a work item's fields | Rejected: they state them at creation ([goal 1](requirements.md#2-goals)), and TJ can't tell an honest change from a dodge |

</details>

<details>
<summary>The other accepted decisions this step builds on</summary>

| # | Chosen | Rejected because |
| --- | --- | --- |
| D4 | One `broken` mark for the work item | A mark per part: two labels for every part, and the requirements speak of the work item's mark |
| D7 | The check runs in `tj handoff`, before the handoff is recorded | The new session's start: its refusal would show in a tab the agent can't see |
| D11 | Start and warn, for each place read | Tommy's decision of 19 Dec ([requirements](requirements.md#7-open-questions)) |

</details>

---

## 7. What could go wrong

| Risk | What is done about it |
| --- | --- |
| An agent gets round "only a person" on purpose | Not stopped. [Section 5](#5-what-an-agent-can-still-do) lists each way and what would close it, and the plan keeps the gap |
| Every handoff waits on GitHub or Azure Boards | One request for the work's own work item, and one or two for each tracker's list. A repository with no parts, and work that needs no part, read nothing. A tracker that fails once isn't asked again in that handoff |
| GitHub or Azure Boards limits requests | The refused request counts as "couldn't check": the work starts with the warning |
| A check that couldn't read goes unnoticed | The handoff prints a line for each place, and `tj priority` shows the same when it runs. Nothing collects them: TJ has no alerting. Step 3 puts what is broken in front of each session |
| One broad broken work item stops too much | Only less important work that needs its parts waits. A person allows a start, lowers the priority or takes the mark back |
| A P3 fault in a part every change needs stops every task | As designed: a task has no priority. The refusal says to name the work item, and a P3 work item starts |
| Agents leave `--item` out | For a part every change needs, a task is stopped more often, never less. For a part only some work items need, TJ can't know a task needs it and doesn't guess |
| Two repositories keep work items in one tracker | They share its part names, as step 1 says, so a part named in both is broken in both. A part only the other lists reads as missing here and stops nothing |
| The store starts again when this ships, losing unfinished records | [Running it](#9-running-it): finish them first. TJ keeps the old store as a copy |
| A session left open across the merge holds the old store, so the new build can't start its own | Seen on 23 Dec 2026, when step 1 merged with eight sessions open: `tj review` and every other command that needs the store refused to run. [Running it](#9-running-it) closes every session first. TJ doing that itself is outside step 2 |
| A handoff stops between its check and its record | Nothing is recorded, and running it again checks again. A go-ahead is spent only by the write that records the handoff |
| Two handoffs use one go-ahead at once | The write spends a go-ahead only if it is still unspent, so the second is refused |
| The main branch is this clone's, not GitHub's | A merge not yet fetched isn't seen until `git fetch`, and a local commit to it counts, as for parts and plugins today |
| A person's own handoff is refused | The check doesn't ask who runs the handoff. They allow it and repeat it |
| Other open pull requests change `tj handoff` ([#635](https://github.com/tjentic/tjentic/pull/635), [#541](https://github.com/tjentic/tjentic/pull/541)) | The check is one call before the handoff is recorded. Whichever merges second merges `main` in first |
| An Azure DevOps Server gives no `System.Parent` | Not verified on a server. A sub-issue is then refused like other work, and a person allows it |
| Who reads `tj handoff`'s output | Agents and TJ's tests. A refusal is text on standard error and a failing exit, like its other refusals, and its JSON line is unchanged |

---

## 8. The tests

Integration tests in `tests/it` run the installed entry point against the fake `gh`, the fake Azure server and the fake Kitty they use today, with a temporary database.

| Done when | Passes when | Where |
| --- | --- | --- |
| 2. A broken part refuses | With #374 open, P1, broken and affecting `review`, and `needs = ["review"]`: `tj handoff TASK --item '#546'`, P2, exits non-zero naming #374 and `tj priority allow`, records no handoff and opens no tab. A task with no `--item`, a piece of work nobody holds with `--next`, and `--to` are refused the same way. A broken P2 refuses P3 work | `claude.rs`; unit tests for the rule |
| 3. Others start | With `docs` broken, work that needs only `ci` starts. `--item '#374'` starts, and so does #700, a P3 sub-issue of #374; #700's own sub-issue is refused. P1 work, and P1 work against a P1 fault, start. A broken work item missing a field stops nothing. `--item '#5460'`, which the tracker says doesn't exist, is refused | `claude.rs`; unit tests |
| 4. A person allows one | In `tmux`, `tj priority allow ID` answered `374` records the account, the computer and the time. The repeated handoff starts and marks the go-ahead used. Handing off #551 next is refused, and so is #546 again once its handoff is cancelled. A wrong answer, `CLAUDECODE=1`, a recorded open session's `tj` as a parent with the variables removed, or piped input: refused, nothing recorded. A go-ahead doesn't cover a work item marked broken after it. Two handoffs at once start one | `processes.rs`, a new `priority.rs`, `store.rs`; unit tests |
| 5. Closed or unmarked | With #374 closed, or its `broken` label gone, the handoff starts and its refused start is removed. In a session, `tj item edit '#374'` with `--broken=false`, with `--priority P3`, or with an `--affects` that drops `review` is refused; adding `--broken` to another work item isn't | `claude.rs`, `items.rs` |
| 8. Unreachable | With the fake `gh` failing the list, the handoff starts, exits 0 and prints the "couldn't check" line, and the same when it fails the work item's own read. With two trackers and one failing, the other's broken work item still refuses | `claude.rs` |
| Both trackers | GitHub is asked for open issues labelled `broken`, a pull request so labelled is left out, and a sub-issue's reply gives its parent. Azure Boards is asked for open work items tagged `broken`, and `System.Parent` gives the parent | `github.rs`, `azure.rs` |

- **`tj priority`** prints each section of [4.7](#47-what-tj-priority-shows) from a fake tracker and a database holding a waiting and a used refused start (`priority.rs`).
- **Unit tests beside the code:** each row of [4.1](#41-the-rule)'s two tables; a refused start's three states and what each refuses; which edits take back what stops work.
- **The `tmux` case** runs on Linux and macOS, as `processes.rs` does. Windows runs every refusal of `tj priority allow`, which need no terminal.

---

## 9. Running it

**Before it is used:** the build that holds step 1; a repository that lists `parts` and `needs` on its main branch and selects a tracker; and a `gh` or Azure sign-in. A repository without these isn't checked, and nothing changes for it.

1. **Before the pull request that builds step 2 merges,** on each machine: finish every unfinished request to create a work item with `tj item resolve`, and let pull-request waits and waiting handoffs finish. The store's layout changes, so TJ starts a new store.
2. **Close every session TJ opened on the machine.** One left open holds the old store, and the new build then refuses each command that needs the store, `tj review` and `tj handoff` among them, until it ends.
3. **Merge it.** Every `tj` that follows `main` updates itself the next time it starts a session or a handoff, on Linux and macOS. On Windows it prints the `cargo install` command to run, as [keep TJentic current](../../docs/sessions/README.md#keep-tjentic-current) says.
4. **The first run of the new build** copies the store beside itself and starts an empty one, as [when the store is reset](../../docs/sessions/README.md#when-the-store-is-reset) says.
5. **Nothing is refused yet.** On 23 Dec 2026 no open issue of `tjentic/tjentic` carried the `broken` label. The check takes effect when a work item with every field is marked broken.

**Going back:** install the earlier build pinned to its commit and restore the store's copy, as [keep TJentic current](../../docs/sessions/README.md#keep-tjentic-current) says. Step 2 writes nothing to a tracker, so nothing there needs undoing.

---

## 10. Delivery

This design is one pull request, for Tommy's acceptance. The code is one more, from `main`, built in this order once the design is accepted:

| Step | Ships | Acceptance cases | State |
| --- | --- | --- | --- |
| 1 | Both trackers list the open work items marked broken, and a work item read back says its parent | "Both trackers" | Not started |
| 2 | The rule | Unit tests for [4.1](#41-the-rule) | Not started |
| 3 | `tj handoff --item`, the check, the refused start, the store's new tables | Done when 2, 3, 5 and 8 | Not started |
| 4 | `tj priority` and `tj priority allow` | Done when 4, and `tj priority`'s output | Not started |
| 5 | The refusal in `tj item edit` | Done when 5's edits | Not started |
| 6 | The docs: [`docs/workflows`](../../docs/workflows/README.md), [`docs/items`](../../docs/items/README.md) and [`docs/architecture`](../../docs/architecture/README.md); the plan's gap, with [section 5](#5-what-an-agent-can-still-do)'s rows | The docs check | Not started |

That pull request marks this page Built. Steps 3 to 5 of the [requirements](requirements.md) get designs of their own.

---

## 11. Rust design checklist

| Decision | Answer |
| --- | --- |
| Crates | The existing package `tj` |
| Modules | `domain::priority`, which holds `Priority`, gains the check's model: `Start`, `Subject`, `Stopper`, `Refusal`, `Standing`, `Person`, `Verdict` and `Unchecked`. New `domain::priority::ports` holds `Refusals`, and new `domain::priority::service` holds `admit`. New `sqlite::refusals` stores refused starts. New `cli::priority` runs `tj priority` and `tj priority allow`. New `cli::person` holds the test of who is asking, which `cli::priority` and `cli::items` use |
| Visibility | As the crate does: what the binary uses from the library is `pub`, and the rest is `pub(crate)` or private |
| Wiring | `cli::handoff` reads the main branch's parts and `needs` and every listed tracker, builds each adapter as `cli::items` does, and passes them, the store and the clock to `service::admit` before `Store::record_offer`. `cli::priority` runs `cli::person`'s test, then `Refusal::allow`, then saves. `cli::items` runs the same test before an edit `Item::releases` reports |
| Names | `Start` is what one handoff asks to start. `Subject` is what it is for. `Stopper` is a broken work item that stops it. `Refusal` is a refused start. `Standing` is where a refusal stands. `Person` is who allowed one. `Verdict` is what the check found. `Unchecked` is a place it couldn't read. None has a category word |
| Values | `Subject` is `Item(Reference)` or `Task(String)`, the task's text as given. `Stopper` holds a work item's `Reference`, `Priority` and `Title`, and the parts it shares with the start, at least one. `Person` holds the computer's account and name, unchecked. `--item` parses to a `Reference`, which exists, where the command reads it |
| Entities | `Refusal`, with a `TypedUuid<Refusal>` assigned before the store sees it, private fields and getters |
| Aggregates | `Refusal` owns its stoppers and its standing by value, and names the handoff that used it by `TypedUuid<Transfer>`. `handoff::Work` gains its work item, an `Option<Reference>` |
| State | `Standing` is `Waiting`, `Allowed { by, at }` or `Used { by, at, transfer, used_at }`. `Refusal::refuse_again` replaces the stoppers, and returns a go-ahead that no longer covers them to `Waiting`. `allow` moves `Waiting` to `Allowed`, and `spend` moves `Allowed` to `Used`. Each returns a result |
| Behaviour | `Start::stopped_by(&[Item])` is the rule. `Refusal::covers(&[Stopper])` says whether a go-ahead still holds. `Item::releases(&Item)` says whether an edit takes back what stops work. One free function, `service::admit`, which has no single receiver |
| Events | None: the next handoff reads a go-ahead, and nothing is published |
| Ports | `Tracker` gains `open_broken`, the open work items marked broken, unchecked, and `Saved` gains `parent`, which `read` and `open_broken` fill. `Refusals` is TJ's store. Neither exists only to be mocked. The clock is passed in |
| Wire and row types | `github::issues` reads `parent_issue_url`. `azure` reads `System.Parent`, and gains the query for open work items tagged `broken`. `project` gains reading every tracker the main branch lists. `sqlite::refusals` owns its rows. No domain type derives serde |
| Storage | Diesel on SQLite. New tables `refusals` and `refusal_stoppers`, and `items` gains a nullable work item. The baseline under `migrations/` is rewritten and `schema.rs` regenerated, so each store starts again ([section 9](#9-running-it)). `Store::record_offer` owns the one transaction that records a handoff and spends its go-ahead. Failures map as today, with a go-ahead already spent as a conflict. `Refusal::restore` runs the live transitions |
| Error enums | `ports::BrokenError` for `open_broken`. `service::AdmitError`: the work item doesn't exist, no listed tracker holds it, the settings don't read, or the store failed. `priority::AllowError` and `priority::SpendError` for the two transitions. `cli::person::PersonError`: in a session, under one, no terminal, or a wrong answer. A tracker TJ couldn't read is an `Unchecked` value, not an error |
| Panics | None new |
| Crates compared | **The account and computer name:** `sysinfo` 0.40.5 (30 Nov 2026, 2,460 dependents), already a dependency, with its `user` feature added, chosen; `whoami` 2.1.3 (11 Aug 2026, 514), a new crate for the same two values; `hostname` 0.4.2 (793) and `gethostname` 1.1.0 (393), the name only. **Parent processes:** `sysinfo`, as `runs_under` uses it today. **The question:** the standard library, as `cli::codex`'s trust question does; `dialoguer` 0.12.1 (7 Dec 2026, 2,539) and `inquire` 0.9.5 (15 Nov 2026, 1,177) draw richer prompts than one typed line needs |
| Tests | [Section 8](#8-the-tests). Unit tests sit in the file they test. Integration tests are modules of `tests/it`, against real SQLite in a temporary folder and the suite's fake `gh`, Azure server and Kitty. No port is mocked |
| Toolchain | `sysinfo`'s `user` feature. No change to the edition, the toolchain pin, the features or the checks. No `unsafe` |

---

## 12. Open questions

None. Each decision in [section 1](#1-does-tj-start-the-work) is made, and waits only for Tommy's acceptance.

---

## 13. Glossary

| Word | Meaning |
| --- | --- |
| Affects | The parts a work item breaks or changes |
| Broken | A work item's mark that the parts it affects are broken now |
| Go-ahead | A person's permission for one refused start |
| Main branch | The repository's default branch, as this clone last fetched it |
| Needs | The parts a work item depends on. The repository's `needs` are what every change there needs |
| Part | A named piece of a repository, listed in its `parts` |
| Priority | P1, P2 or P3, as the [requirements](requirements.md#7-open-questions) define them |
| Refused start | TJ's record of a handoff it refused because of what is broken |
| Session | One conversation with Claude or Codex |
| Stops | A broken work item stops less important work that needs a part it affects |
| Task | A handoff that names no work item |
| Tracker | Where a repository keeps its work items: GitHub Issues or Azure Boards |
| The work | What one handoff starts: a work item, or a task |
| Work item | A GitHub issue or an Azure Boards work item |
| Worktree | A checkout of the repository in a folder of its own |

Not verified:

- Azure Boards' `System.Parent`, and its query for a tag, against a live project or an Azure DevOps Server;
- that GitHub's issue list matches the `broken` label in any case, as its label names do;
- `sysinfo`'s account name on Windows.

The code was read on 23 Dec 2026 at `ed58633e`.

Sources, read 23 Dec 2026:

- **What was decided:** [the requirements](requirements.md); the [dropped design](https://github.com/tjentic/tjentic/blob/870764a6/designs/priority/design.md) and its [fuller draft](https://github.com/tjentic/tjentic/blob/f4746be6/designs/priority/design.md); [`VISION.md`](../../VISION.md); [`AGENTS.md`](../../AGENTS.md); the [plan](../../plans/migration/PLAN.md).
- **How TJ works now:** [`docs/items`](../../docs/items/README.md), [`docs/workflows`](../../docs/workflows/README.md) and [`docs/sessions`](../../docs/sessions/README.md).
- **Work items:** [#602](https://github.com/tjentic/tjentic/issues/602) and [#612](https://github.com/tjentic/tjentic/issues/612).
- **Code, under `src/`:** `cli/handoff.rs`, `cli/items.rs`, `cli/codex.rs`, `domain/item.rs` with its `handoff` and `ports`, `domain/part.rs`, `domain/priority.rs`, `domain/session.rs`, `project.rs`, `project/parts.rs`, `github/issues.rs`, `azure.rs`, `sqlite/schema.rs` and `sqlite/baseline.rs`.
- **Outside:** GitHub's API for `tjentic/tjentic`'s issue list, #602's sub-issues and #624, read with `gh`; crates.io for the crates compared.
