# Design: the check before work starts

| Fact | Value |
| --- | --- |
| Status | Proposed, 23 Dec 2026. Tommy accepts the high-level design: this table, "In 30 seconds" and [does TJ start the work?](#1-does-tj-start-the-work) |
| Level | Full ([blast radius and level](requirements.md#6-blast-radius-and-level)) |
| Requirements | [What comes first](requirements.md), accepted by Tommy on 19 and 20 Dec 2026. This page links them and doesn't repeat them. |
| Work item | [#602](https://github.com/tjentic/tjentic/issues/602) |
| Scope | Step 2, the check: [done when](requirements.md#5-done-when) 2, 3, 4, 5 and 8, and [goals](requirements.md#2-goals) 2 to 5 |
| Builds on | Step 1, the fields, as [`docs/items`](../../docs/items/README.md) describes them, and the [decisions](https://github.com/tjentic/tjentic/blob/870764a6/designs/priority/design.md#5-decisions) Tommy accepted on 20 Dec 2026: the table below restates D4, D7, D8, D9 and D11 |
| Code read | `main` at `ed58633e`, 23 Dec 2026 |

### In 30 seconds

- **`tj handoff` checks before it starts work.** It refuses work that needs a part of the repository, such as its review, that a more important open work item says is broken. It names that work item.
- **A handoff says which work item it is for with `--item`.** Without one it is a task: it still works, needs what every change in the repository needs, and counts below every priority.
- **A broken work item never stops its own fix,** nor a direct sub-issue of it, nor work of the same or a higher priority. When the work items can't be read, work starts with a warning.
- **A person allows one refused start** with `tj priority allow`, in their own terminal: a go-ahead. `tj priority` lists what is broken, what was refused and every go-ahead given.
- **The limit.** This stops an agent's mistake, not an agent that sets out to get round it. Tommy's rule of 23 Dec 2026, that what an agent may not do it can't do, isn't met yet ([what an agent can still do](#5-what-an-agent-can-still-do)).

---

## 1. Does TJ start the work?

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
    higher{"Is that work item more<br>important than this work?"}
    allowed{"Has a person allowed<br>this one start?"}
    refuse("TJ refuses, naming the<br>broken work item and how<br>a person allows the start")

    start --> read
    read -->|"no"| warn
    read -->|"yes"| broken
    warn --> starts
    broken -->|"no"| starts
    broken -->|"yes"| higher
    higher -->|"no"| starts
    higher -->|"yes"| allowed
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
questions.higher = { text = "Is that work item more important than this work?", answers = { no = "starts", yes = "allowed" } }
questions.allowed = { text = "Has a person allowed this one start?", answers = { yes = "starts", no = "refuse" } }
steps.warn = { text = "TJ says what it couldn't check", then = "starts" }
outcomes.starts = { text = "The work starts" }
outcomes.refuse = { text = "TJ refuses, naming the broken work item and how a person allows the start" }
```

</details>

"Tommy" marks a decision already made, restated here for acceptance. "New" is made by this design. [Options considered](#6-options-considered) has the options behind each.

| # | Decision | Status | Why | What it affects |
| --- | --- | --- | --- | --- |
| 1 | `tj handoff` checks before it records the handoff (D7) | Tommy, 20 Dec | The refusal shows in the tab that asked, and nothing is recorded or opened | Control: what an agent may start |
| 2 | A new option, `--item`, names the handoff's work item, and a piece of work keeps the first one TJ reads for it. Without one the handoff is a task: it still works, needs what every change in the repository needs, its `needs` setting, and counts below P3 | New | Handoffs keep working without a work item (Tommy, 23 Dec). TJ never guesses one from a task's words, and nobody ranked a task | What you see: the new option. Control: a broken part every change needs stops every task |
| 3 | "More important" is a higher priority: P1 over P2 over P3. The same priority starts | New, from Tommy's words of 23 Dec | Priority says which comes first. Equal work can't stop each other both ways | Control |
| 4 | A broken work item never stops its own fix: one `broken` mark covers every part it affects (D4), and a direct sub-issue counts at its priority. A more important broken work item still stops a less important fix | Tommy, 20 Dec; counting a sub-issue at its parent's priority is new | The fix starts, split or not, and P1 comes before everything else | Control |
| 5 | TJ reads what is broken at every handoff, from the open work items of each tracker the main branch selects. When a tracker can't be read, the work starts and TJ says so (D11). A work item that doesn't exist is refused | New; the warning is Tommy's, 19 Dec | A closed work item counts at once. An outage mustn't stop work, and a mistyped reference isn't one | Cost: a few requests a handoff, no model request |
| 6 | A person allows one refused start with `tj priority allow`. TJ's database keeps every go-ahead and `tj priority` lists them (D9). One covers only the broken work items its refusal named, and lapses after a day unused | Tommy, 20 Dec; what it covers is new | One yes is for one start, past the faults the person saw | Shared data: each machine's store starts again, keeping a copy |
| 7 | A person is told from an agent by the clients' variables, the parent processes and a question at a terminal (D8) | Tommy, 20 Dec | TJ can build no channel today that an agent's shell can't reach | It stops mistakes only: Tommy's rule of 23 Dec isn't met ([what an agent can still do](#5-what-an-agent-can-still-do)) |
| 8 | Only a person at a terminal, who types the work item's number, takes back a broken mark with `tj item edit`, or lowers the priority or drops an affected part of a work item marked broken. In a session or a script it refuses | New | Otherwise TJ's own command lifts every refusal with no person | Control. What you see: your own such edit asks a question |

---

## 2. A worked example

In a repository whose settings say `needs = ["review", "ci"]`, so every change there needs its review and its CI:

1. **An agent files a fault.** `tj item create --title "Re-reviews never settle" --type Bug --priority P1 --affects review --broken --needs ci …` creates #374.
2. **Another agent hands off a rename.** `tj handoff "Rename the parser module" --item '#546' --title "Parser rename" --lane L4 --reason "Specified rename"`. #546 is P2.
   - Every change here needs `review`, and #374 is more important and says it is broken, so TJ refuses. No handoff is recorded and no tab opens.

   ```text
   tj: not started. #546 (P2) needs review, as every change here does, and #374 (P1) says
   review is broken: Re-reviews never settle. #374 comes first.
   To start this once anyway, a person runs `tj priority allow 3f2a9c1e` in their own
   terminal, outside any session. Tell them; don't work around it.
   ```

3. **The agent repeats it as another work item's.** The same handoff with `--item '#374'` is refused: this work was refused as #546, and stays #546's.
4. **A task is refused too.** `tj handoff "Review the parser change" …` names no work item, so it counts below every priority.
   - The refusal adds: "This handoff names no work item: if it is for one, name it with --item. If a person allows it, repeat it word for word."
5. **The fix starts.** `tj handoff "Stop re-reviews repeating" --item '#374' …` starts, and so does #700, a P3 sub-issue of #374.
   - #560, a P1 work item, starts too: #374 isn't more important than it.
6. **Tommy allows the rename once.** In his own terminal:

   ```text
   $ tj priority allow 3f2a9c1e
   Refused today at 14:02 in /home/tommy/projects/tjentic/tjentic:
     #546 (P2) "Rename the parser module", which needs review
     stopped by #374 (P1), which says review is broken: Re-reviews never settle
   Type 374 to allow this one start: 374
   Allowed. The next handoff of #546 from that folder starts, in any words, within a day.
   The one after is checked again.
   ```

   - The agent repeats its handoff and it starts. `tj priority` shows "by tommy@arch on 23 Dec at 14:05, used at 14:06", and keeps showing it.
   - Handing off #551 next is refused.
7. **GitHub can't be reached.** A handoff starts, and prints:

   ```text
   tj: couldn't check what is broken in tjentic/tjentic: GitHub couldn't be reached. The start goes ahead.
   ```

8. **#374's fix merges and #374 closes.** Nothing is refused.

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
| TJ's database | SQLite, as today | Refused starts, go-aheads, and the work item a piece of work keeps |
| The terminal | Standard input and standard error | The question `tj priority allow` and a person's `tj item edit` ask |

---

## 4. The plan

### 4.1 The rule

Below, a **broken work item** is an open one that has every field and is marked broken. One missing a field stops nothing, as step 1 decided: `tj priority` lists it so a person can complete it.

What the work has to compare:

| The work | The priority it counts at | The parts it needs |
| --- | --- | --- |
| A work item, named with `--item` or kept by the piece | Its own | Its needs, and the repository's `needs` |
| A task | None: below P3 | The repository's `needs` |
| A work item missing a field | The one it has, if it is P1, P2 or P3; otherwise none | The needs it has, and the repository's `needs` |

A direct sub-issue of a broken work item counts at that work item's priority, when it is higher than its own.

A broken work item stops the work when both are true:

1. **A part it affects is one the work needs.**
2. **Its priority is higher than the one the work counts at.**

With `needs = ["review", "ci"]`, #374 at P1 breaking `review`, and #400 at P2 breaking `ci`:

| The work | Counts at | What happens |
| --- | --- | --- |
| #374's fix, and #560, another P1 work item | P1 | Start |
| #700, a P3 direct sub-issue of #374 | P1 | Starts |
| #400's fix, and #546, another P2 work item | P2 | Refused because of #374 |
| A task | Below P3 | Refused because of #374 and #400 |

Why each holds:

- **Only what is written down.** The rule reads the work items and the repository's settings, and nothing else ([goal 3](requirements.md#2-goals)).
- **A broken work item never stops its own fix.** Its priority isn't higher than its own, nor than a direct sub-issue's, which counts at it.
- **A more important fault comes first.** #400's fix needs `review`, as every change does, so it waits for #374: P1 "comes before everything else" ([priorities](requirements.md#7-open-questions)).
- **No deadlock.** Only a higher priority stops, so the most important broken work item and its direct sub-issues always start, and work of one priority never stops each other.
- **One mark, every part.** A broken work item says every part it affects is broken (D4), so a fault in one part belongs in a work item of its own.
- **Direct sub-issues only.** A sub-issue's work is work on its parent. A sub-issue of a sub-issue counts at its own priority (Tommy, 20 Dec).
- **The fix names its work item.** A fix handed off without `--item` is a task and is refused like one. The refusal says to name the work item.
- **Nothing to stop, nothing read.** A repository that lists no parts isn't checked and reads no tracker. Nor does a task where the repository's `needs` is empty.

### 4.2 Naming the work item

```sh
tj handoff "Rename the parser module" --item '#546' --title "Parser rename" --lane L4 --reason "Specified rename"
```

A **piece of work** is what `tj handoff` already tells apart: the worktree and the first argument, the task's words or, with `--next`, TJ's name for the piece.

- **What `--item` takes.** A work item as `tj item show` reads one: `#546`, `546`, its URL, or `provider:scope:id`. `tj sessions link` names a work item with an option of the same name.
- **Where the repository lists no parts,** `--item` does nothing: TJ doesn't check it, read it or keep it, and the handoff starts as it does today.
- **Made a reference** with no request, from the main branch's trackers. A bare number is in the only tracker, or the default one. With several and no default it is refused, naming them.
- **Refused references.** One that no listed tracker holds is refused, and so is `--item` where the main branch lists parts and no tracker.
- **Kept once read.** When TJ has read the work item and the handoff starts, the piece keeps it, and `tj item status` shows it. A refused handoff's work item stays with its refused start. TJ keeps none it didn't read.
- **A later handoff of the piece** may leave `--item` out: it is checked as the kept work item. A piece that keeps none takes the one a later handoff names.
- **One work item a piece.** A handoff that names another work item for the piece is refused, naming the kept one. The same holds for the words of a refused start, so a refused handoff can't be repeated as another work item's.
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

In this order, stopping as soon as the answer is known. Only steps 4 and 5 send a request:

1. **The repository's parts and `needs`,** from the main branch, as `tj item create` reads its parts today. No parts: the work starts as it does today, and nothing more is read, checked or kept.
2. **`--item`,** made a reference from the trackers the main branch lists, every one in `.tjentic/tracker.toml`, those with `create = "deny"` too.
3. **TJ's database:** the work item the piece keeps, or the one a refused start in the same words holds.
4. **The work's own work item,** when it has one: its priority, its needs and its parent. The parent comes in the same reply: GitHub's `parent_issue_url`, or Azure Boards' `System.Parent`.
5. **The open work items marked broken,** from each tracker, unless the work needs no part.
   - **GitHub Issues:** the repository's issue list, filtered to open issues with the label `broken`. One request returns each issue's type, labels and priority, 100 issues at a time. Pull requests in the list are left out.
   - **Azure Boards:** one query for open work items tagged `broken`, of the types the settings map, then one read of their fields.
6. **TJ's database again:** the work's refused start, read, decided on and written in the one transaction that records the handoff or the refusal.

Both settings are read from the main branch, not the checkout, so a branch can't loosen its own check.

### 4.5 When TJ can't read

| What fails | What TJ does |
| --- | --- |
| A tracker's list of broken work items: no network, a server error, no sign-in, a request limit, no answer in a minute | The work starts, with one line for that tracker. Broken work items read from another tracker still count |
| The work's own work item, for any of those reasons | The work starts, with one line. TJ can't compare a priority it didn't read, and a piece that keeps no work item yet keeps none |
| The tracker says the work's own work item doesn't exist | Refused, naming it: a mistyped reference isn't an outage. Nothing is recorded or kept |
| This repository's `.tjentic/config.toml` or `tracker.toml` doesn't read | Refused, with the error, as `tj item create` does: it is a local mistake |

- **TJ refuses only on what it read.**
- **One failure per tracker.** Once a tracker fails, TJ asks it nothing more in that handoff, so a tracker that doesn't answer costs one wait of at most a minute.

### 4.6 A refused start and a go-ahead

A **refused start** is TJ's record of one refusal of a handoff. A **go-ahead** is a person's permission for it.

- **What TJ records when it refuses:** an ID, the worktree, the handoff's words, its work item if it has one, each broken work item that stops it with its priority, parts and title, and when.
- **Which work it is for.** The work item, in whatever words it is handed off again. For a task, its words. Both within one worktree, and that work has at most one refused start waiting or allowed.
- **The same words stay the same work.** While it waits or is allowed, a handoff from its worktree in its words is checked as its work item, and naming another is refused. A refused task may name its work item, and is then checked as it.

`tj priority allow ID` takes the ID or its first eight characters or more. It refuses, recording nothing, when it runs:

- **inside a session:** Claude Code and Codex set variables in every command they run, which `tj` already reads to know who calls it;
- **under a session:** a parent process is the `tj` of a session the database records as open, matched by process ID and start time. This catches the variables being removed;
- **without a terminal,** or when the answer to its question isn't the broken work item's number. With several, it asks for the first it lists.

Then it records who allowed it, as the computer's account and name, and when. That says where and when, not who: an agent runs as the same account ([what an agent can still do](#5-what-an-agent-can-still-do)).

Where a refused start stands, and what moves it:

| It stands | What happens | It becomes |
| --- | --- | --- |
| Waiting | The work is handed off again, and is still stopped | Waiting, with the broken work items that stop it now. The handoff is refused |
| Waiting | The work is handed off again, and nothing stops it | Removed: the work starts, and nobody allowed anything |
| Waiting | A person allows it | Allowed |
| Allowed | The work is handed off again, and only broken work items the go-ahead named stop it | Used: the work starts. The database write that records the handoff marks it used, so one yes never covers two starts |
| Allowed | The work is handed off again, and a broken work item filed or marked since stops it | Not used. The handoff is refused, and a new refused start, with a new ID, waits for a new yes |
| Allowed | The work is handed off again, and nothing stops it | Not used: the work starts without it |
| Allowed | A day passes | Not used: a yes nobody used doesn't wait for whoever repeats the handoff later |
| Used, or not used | Anything | Kept as it is, for good. The same work refused later gets a new refused start |

- **A go-ahead is never removed.** Used or not, it stays in the database with who gave it and when.
- **`tj priority allow` on one already allowed, used or not used** refuses, saying where it stands, and names the work's waiting refused start if it has one.
- **Each decides in one database transaction.** A handoff reads its refused start, decides and writes after its tracker reads. `tj priority allow` saves only if the refused start still waits with the broken work items it showed; otherwise it shows the new list and asks again.
  - So neither overwrites the other, and no go-ahead covers a fault the person didn't see.
- **A task's go-ahead is for its exact words.** `tj priority allow` says so, and the refusal tells the agent to repeat the handoff word for word.
- **A handoff TJ couldn't check** starts with its warning and moves nothing: a waiting or allowed refused start stays as it is.
- **Cancelling a handoff doesn't give its go-ahead back.** The next handoff of the work is checked again.
- **A handoff whose tab failed to open** still waits: `tj handoff --retry` opens it again, with no new check.

### 4.7 What `tj priority` shows

Run in a repository, it reads [what TJ reads](#44-what-tj-reads) at a handoff, and TJ's database:

```text
Broken
  #374  P1  affects review   Re-reviews never settle
        Every change here needs review: only P1 work and #374's direct sub-issues start.
  #391  P3  affects docs     The docs build fails
Marked broken, but missing fields, so they stop nothing
  #380  missing: priority, done when
Couldn't check
  boards: Azure Boards couldn't be reached
Refused, waiting for a person
  3f2a9c1e  #546 "Rename the parser module", stopped by #374, today at 14:02
  71b0e4d2  task "Review the parser change and report each finding with its fi…", stopped by #374, today at 14:10
Go-aheads, newest first
  9c1d07aa  #551 "Split the lexer", by tommy@arch on 23 Dec at 14:05, used at 14:06
  52aa1f09  #530 "Rename the store module", by tommy@arch on 21 Dec at 09:12, not used
```

- **Waiting refused starts** are listed only while a broken work item still stops them.
- **Go-aheads** are all listed, for every worktree of the repository, whatever has closed since.
- **A handoff's words** take one line: the first line of its first argument, cut to 60 characters. Each character that could break, hide or reorder the line is shown escaped, as TJ shows other text an agent controls. `tj priority allow` prints them the same way.

Which open work items wait on each part is step 3's, with what a session shows.

### 4.8 Taking back a broken mark

`tj item edit` already changes a work item's fields. For an open work item marked broken, with or without every field, it now makes these edits only for a person at a terminal:

- removing its broken mark (`--broken=false`);
- lowering its priority;
- dropping a part it affects.

How it tells:

- **Inside or under a session, or without a terminal,** it refuses, as `tj priority allow` does.
- **A person at a terminal** is asked to type the work item's number, and a wrong answer changes nothing. Removing the label in GitHub or Azure Boards needs no TJ.
- **A checkout's own `tracker.toml`.** In or under a session, `tj item edit` refuses every edit of an open work item marked broken while the checkout's `.tjentic/tracker.toml` differs from the main branch's, committed or not.
  - So no edit made under other settings, such as another `types` map or priority place, makes it read as missing a field.

Marking a work item broken, raising a priority and adding a part stay open to agents: agents mark while a person can overrule (Tommy, 19 Dec, in the [requirements](requirements.md)' sources).

---

## 5. What an agent can still do

Tommy, 23 Dec 2026, on [#612](https://github.com/tjentic/tjentic/issues/612): "anything that you cant do you shouldnt be able to do by THE INVARIANT, if you can technically do it then tjentic is broken."

**Step 2 doesn't meet that rule for "only a person allows".** An agent runs as your account, with your sign-ins, so step 2 can refuse it only where it uses TJ's own commands as given.

That is what Tommy accepted on 20 Dec as enough for now ([open questions](requirements.md#7-open-questions)). Accepting this design accepts it again, knowing the rule of 23 Dec.

| What an agent does | After step 2 | What would close it |
| --- | --- | --- |
| Runs `tj priority allow` from its session, with or without the session's variables | Refused | Nothing more |
| Runs `tj item edit` from its session to take back a broken mark, or to edit a broken work item under tracker settings of its own | Refused | Nothing more |
| Repeats a refused handoff as another work item's, the broken one's included | Refused: its words keep the work item they were refused as | Nothing more |
| Hands the same work off in other words, as the broken work item's or a P1 one's. Or names the broken work item for a task that named none | Works: TJ believes what a handoff says it is for | Nothing in step 2 can: TJ can't tell which work item a task serves. `tj item status` shows what each piece named |
| Opens a terminal tab of its own and types the answer into it, as Kitty's remote control, `script` or `setsid` allow | Works | The go-ahead given through TJ's own view, which takes your keys ([core step 9](../core.md#69-step-9-tjs-own-view-for-your-main-claude-conversation)), or through TJ's GitHub App, whose key agents never hold ([#192](https://github.com/tjentic/tjentic/issues/192)) |
| Writes TJ's database, or replaces `tj` with a build that doesn't check | Works | The check and its record kept where your account's shell can't write, which the App gives and a local file can't |
| Edits work items with `gh`, `az` or `curl`: removes the mark, lowers the broken work item's priority | Works | TJ counting only changes made through its App |
| Restates its own work through TJ: a higher priority, fewer needs, or a new sub-issue of the broken work item | Works | Nothing in step 2 can: agents state these honestly every day, and TJ judging them is a [non-goal](requirements.md#3-non-goals). The tracker shows the change |
| Commits a change of `needs` to its clone's main branch | Works | Reading the settings from GitHub, not the clone |
| Does the work without `tj handoff`, in its own session or a client's own subagent | Not checked (Tommy, 20 Dec) | Revisited when TJ's own view sees the first prompt |

- **What step 2 gives:** the agent that is refused, shown the command, and runs it itself, is refused again. That is the mistake seen on 23 Dec with the review's tick boxes.
- **What shows a forgery afterwards:** `tj priority` lists every go-ahead with its account, computer and time, whatever has closed since, so you see one you didn't give.
- **What that list can lose:** an agent that writes the database can remove a go-ahead, and a store that starts again keeps them only in its copy.
- **Closing the broken work item isn't in the table.** It lifts the refusal whoever closes it ([done when 5](requirements.md#5-done-when)), so an agent that merges the fix unblocks the work.
- **The gap stays in the [plan](../../plans/migration/PLAN.md#core-rebuild),** beside the review status's, with its acceptance case. The pull request that builds step 2 adds the rows above that the plan lacks.

---

## 6. Options considered

<details>
<summary>How does a handoff say which work item it is for? (decision 2)</summary>

| Option | What happens | Decision |
| --- | --- | --- |
| A new option, `--item REF` | The reference is typed, and checked before anything is recorded | Chosen |
| Read the first argument as a work item when it looks like one, such as `#546` | A task's wording decides how it is checked, and other text with a colon reads as a reference today | Rejected: the same work would be checked two ways by its spelling |
| Find `#N` in the task's words | "Review the PR for #150" isn't work on #150 | Rejected: a guess ([goal 3](requirements.md#2-goals)) |
| Require a work item for every handoff | Reviews and investigations have none | Rejected: handoffs keep working without one (Tommy, 23 Dec) |

</details>

<details>
<summary>What does a piece of work keep, and can a later handoff name another work item? (decision 2)</summary>

| Option | What happens | Decision |
| --- | --- | --- |
| The piece keeps the first work item TJ reads for it, a refused start's words keep theirs, and naming another is refused | A refused handoff can't be repeated as the broken work item's. A work item TJ never read is never kept | Chosen |
| Every handoff names its work item afresh | A handoff refused as #546 is repeated with `--item '#374'`, counts at #374's priority and starts with no person asked | Rejected: TJ's own refusal would show the way round it |
| Nothing is kept | A later handoff of the piece that leaves `--item` out is checked as a task, with fewer needs | Rejected: a mistake TJ can prevent by remembering |
| The piece keeps what the handoff names, read or not | A mistyped number given during an outage is kept, and every later handoff of the piece is refused as a work item that doesn't exist | Rejected |

</details>

<details>
<summary>How is a handoff with no work item checked? (decision 2)</summary>

| Option | What happens | Decision |
| --- | --- | --- |
| It needs the repository's `needs`, and counts below P3 | A broken part every change needs stops every task | Chosen: [goal 4](requirements.md#2-goals) gives the repository that list for this |
| Not checked | Leaving `--item` out skips the check | Rejected: #602's fault was ordinary work started while review was broken |
| The same needs, counted as P3 | A P3 fault in a part every change needs stops no task | Rejected: nobody ranked the task. To rank work, give it a work item |
| The handoff states the task's priority or needs | The agent sets the priority that lets it start | Rejected: an agent would allow its own start ([goal 5](requirements.md#2-goals)) |
| It needs every part | Any broken part stops every task | Rejected: "other work starts as usual" ([goal 2](requirements.md#2-goals)) |

</details>

<details>
<summary>What does "more important" mean, and what of equal priority? (decision 3)</summary>

Tommy, 23 Dec: "if its a p2, and it still affects lots of other code, we should work on that over say a p3 ... but the p2 affects something else that needs to be done first".

| Option | What happens | Decision |
| --- | --- | --- |
| A higher priority stops; the same priority starts | A broken P2 stops P3 work that needs its part, and P1 and P2 work goes on | Chosen |
| The same priority stops too | Two broken work items of one priority that need each other's parts stop each other for good | Rejected: neither is "more important" |
| Only P1 stops | A broken P2 stops nothing | Rejected: Tommy's P2 comes before the P3 that needs what it affects |
| Rank by how much it affects, such as how many parts | TJ decides importance by counting | Rejected: the person states importance as the priority. How much it affects already counts: a part every change needs stops every lower start |

</details>

<details>
<summary>Where does TJ read what is broken, and which settings choose the trackers? (decision 5)</summary>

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
<summary>How does TJ know a direct sub-issue, and what priority does it count at? (decision 4)</summary>

| Option | What happens | Decision |
| --- | --- | --- |
| The parent in the work item's own reply | No extra request. GitHub's reply held `parent_issue_url` for #624 on 23 Dec 2026 | Chosen |
| List each stopping work item's sub-issues | One more request, in pages, for each | Rejected |
| Its parent's, when that is higher | The fix of a P1 fault starts whole, whatever priority its sub-issues were filed at. The parent is among the broken work items already read | Chosen: [done when 3](requirements.md#5-done-when) starts a direct sub-issue, whose work is work on its parent |
| Its own, and only its parent can't stop it | #700, a P3 sub-issue of P1 #374, waits for P2 #400, whose fix waits for #374, which waits for #700 | Rejected: a deadlock only a person ends |
| A lower-priority fix isn't stopped by a more important fault either | #400's fix starts while `review`, which it needs, is broken | Rejected: that is the work [done when 2](requirements.md#5-done-when) refuses, and how #602 began |

</details>

<details>
<summary>What does a go-ahead belong to, what does it cover, and how long is it kept? (decision 6)</summary>

| Option | What happens | Decision |
| --- | --- | --- |
| One recorded refused start, and only the broken work items it named | The person sees exactly what they allow | Chosen |
| The work, whatever stops it when the go-ahead is used | An unused yes covers a fault filed later, which the person never saw | Rejected |
| A period, such as an hour | It covers more than one start | Rejected: [done when 4](requirements.md#5-done-when) |
| A comment on the work item | Agents write with the same sign-in, so it proves nothing more | Rejected in D9 |
| It is for the work item, in any words; a task's is for its words | A reworded handoff of #546 still uses its go-ahead | Chosen |
| It is for the handoff's exact words, work item or not | The agent rewords the brief, is refused under a new ID, and the first go-ahead waits for whoever repeats those words | Rejected |
| An unused go-ahead waits for good | A task's go-ahead, never used because the task was reworded, starts a handoff weeks later | Rejected: it lapses after a day |
| Every go-ahead is kept, used or not, and a later refusal of the piece gets a new refused start | `tj priority` shows who allowed each start after the fault is fixed, and a person can allow the same piece again | Chosen |
| The record is removed once its work starts, or reused for the next refusal | A forged go-ahead is gone before the person looks, and a used one can't be allowed again | Rejected: [done when 4](requirements.md#5-done-when) records who allowed it |

</details>

<details>
<summary>How is a person told from an agent? (decision 7, D8)</summary>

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
<summary>Can TJ's own edit command lift a refusal from a session? (decision 8)</summary>

| Option | What happens | Decision |
| --- | --- | --- |
| For any open work item marked broken, only a person at a terminal takes back the mark, the priority or an affected part with `tj item edit` | A person takes back what an agent marked, and answers one question to do it | Chosen: [done when 5](requirements.md#5-done-when) says a person removes the mark. The first design's detail had the same refusal, outside D1 to D16 |
| `tj item edit` stays open | A refused agent runs `tj item edit '#374' --broken=false`, and the fault stops nothing in any session | Rejected: a mistake TJ can see and prevent |
| Only a work item that has every field is covered | A checkout whose `tracker.toml` reads the priority elsewhere makes #374 look incomplete, and the edit goes through | Rejected: the mark is the same label under any settings |
| A session edits a broken work item under any tracker settings | A checkout that maps `Bug` to a type the main branch doesn't know, then `--type Bug`, makes #374 read as missing its type | Rejected: refused while the checkout's settings differ from the main branch's |
| A person's edit asks nothing | A script an agent starts outside its session's process tree edits unasked | Rejected: the same test as the go-ahead, so one rule to learn |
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
| An agent gets round "only a person" on purpose | Not stopped. [What an agent can still do](#5-what-an-agent-can-still-do) lists each way and what would close it, and the plan keeps the gap |
| Every handoff waits on GitHub or Azure Boards | One request for the work's own work item, and one or two for each tracker's list. A repository with no parts reads nothing, nor does a task where `needs` is empty. A tracker that fails once isn't asked again in that handoff |
| GitHub or Azure Boards limits requests | The refused request counts as "couldn't check": the work starts with the warning |
| A check that couldn't read goes unnoticed | The handoff prints a line for each place, and `tj priority` shows the same when it runs. Nothing collects them: TJ has no alerting. Step 3 puts what is broken in front of each session |
| One broad broken work item stops too much | Only less important work that needs its parts waits. A person allows a start, lowers the priority or takes the mark back |
| A P3 fault in a part every change needs stops every task | As designed: a task has no priority. The refusal says to name the work item, and a P3 work item starts |
| Agents leave `--item` out | For a part every change needs, a task is stopped more often, never less. For a part only some work items need, TJ can't know a task needs it and doesn't guess. A piece that keeps a work item is checked as it anyway |
| A piece keeps the wrong work item, such as a mistyped number that exists | Naming another for that piece is refused. The work is handed off afresh, in its own words, with the right one |
| A go-ahead and a handoff of the same work run at once | Each reads and writes the refused start in one database transaction, and the go-ahead is saved only for the broken work items it showed |
| An agent rewords a task a person allowed | It is refused under a new ID and the person is asked again. The first go-ahead lapses after a day. The refusal says to repeat the handoff word for word |
| The list of go-aheads grows | One is added only when a person allows a start. `tj priority` lists them newest first |
| Two repositories keep work items in one tracker | They share its part names, as step 1 says, so a part named in both is broken in both. A part only the other lists reads as missing here and stops nothing |
| The store starts again when this ships, losing unfinished records | [Running it](#9-running-it): finish them first. TJ keeps the old store as a copy |
| A session left open across the merge holds the old store, so the new build can't start its own | Seen on 23 Dec 2026, when step 1 merged with eight sessions open: `tj review` and every other command that needs the store refused to run. [Running it](#9-running-it) closes every session after the merge, the merging one too. TJ doing that itself is outside step 2 |
| A handoff stops between its check and its record | Nothing is recorded, and running it again checks again. A go-ahead is spent only by the write that records the handoff |
| Two handoffs use one go-ahead at once | The write spends a go-ahead only if it is still unspent, so the second is refused |
| The main branch is this clone's, not GitHub's | A merge not yet fetched isn't seen until `git fetch`, and a local commit to it counts, as for parts and plugins today |
| A person's own handoff is refused | The check doesn't ask who runs the handoff. They allow it and repeat it |
| A task's words reach the person's terminal | They are an agent's text, many lines long. `tj priority` and `tj priority allow` print one line of them, cut, with each character that could break, hide or reorder it escaped |
| Other open pull requests change `tj handoff` ([#635](https://github.com/tjentic/tjentic/pull/635), [#541](https://github.com/tjentic/tjentic/pull/541)) | The check is one call before the handoff is recorded. Whichever merges second merges `main` in first |
| An Azure DevOps Server gives no `System.Parent` | Not verified on a server. A sub-issue then counts at its own priority, and a person allows it where that refuses it |
| Who reads `tj handoff`'s output | Agents and TJ's tests. A refusal is text on standard error and a failing exit, like its other refusals, and its JSON line is unchanged |

---

## 8. The tests

Integration tests in `tests/it` run the installed entry point against the fake `gh`, the fake Azure server and the fake Kitty they use today, with a temporary database.

| Done when | Passes when | Where |
| --- | --- | --- |
| 2. A broken part refuses | With #374 open, P1, broken and affecting `review`, and `needs = ["review"]`: `tj handoff TASK --item '#546'`, P2, exits non-zero naming #374 and `tj priority allow`, records no handoff and opens no tab. A task with no `--item`, a piece of work nobody holds with `--next`, and `--to` are refused the same way. A broken P2 refuses P3 work. With P2 #400 breaking `ci` as well, #400's own fix is refused because of #374 | `claude.rs`; unit tests for the rule |
| 2. The work item stays | The refused handoff repeated with `--item '#374'`, or with no `--item`, is refused as #546. A refused task repeated with `--item '#560'`, P1, starts and keeps #560. A piece that started as #546 is refused `--item '#374'` on its next handoff | `claude.rs` |
| 3. Others start | With `docs` broken, work that needs only `ci` starts. `--item '#374'` starts. #700, a P3 sub-issue of #374, starts though P2 #400 breaks `ci`; #700's own sub-issue is refused. P1 work, and P1 work against a P1 fault, start. A broken work item missing a field stops nothing. `--item '#5460'`, which the tracker says doesn't exist, is refused, and nothing is kept | `claude.rs`; unit tests |
| 3. Nothing read | In a repository with no parts, `--item '#5460'`, and `--item` with no tracker listed, start with no request sent, and the piece keeps no work item. In one with parts, `--item` where the main branch lists no tracker is refused | `claude.rs` |
| 4. A person allows one | In `tmux`, `tj priority allow ID` answered `374` records the account, the computer and the time. The handoff of #546 repeated in other words starts and marks the go-ahead used. Handing off #551 next is refused. #546, cancelled and handed off again, is refused under a new ID, which a person allows again. A wrong answer, `CLAUDECODE=1`, a recorded open session's `tj` as a parent with the variables removed, or piped input: refused, nothing recorded. A go-ahead doesn't cover a work item marked broken after it, and is then kept as not used; so is one a day old. A reworded task is refused under a new ID. Two handoffs at once start one | `processes.rs`, a new `priority.rs`, `store.rs`; unit tests |
| 4. At once | A go-ahead answered while a handoff of the same work waits on the fake `gh` is still there afterwards, allowed or used. One answered after a new work item was marked broken isn't saved: the new list is shown and asked again | `priority.rs`, `store.rs` |
| 4. Who allowed stays recorded | After #374 closes and #546 is handed off again, `tj priority` still lists the used go-ahead with its account, computer and time | `priority.rs` |
| 5. Closed or unmarked | With #374 closed, or its `broken` label gone, the handoff starts and its waiting refused start is removed. In a session, `tj item edit '#374'` with `--broken=false`, with `--priority P3`, or with an `--affects` that drops `review` is refused, and so it is for a broken work item missing a field. In a checkout whose `tracker.toml` differs from the main branch's, `tj item edit 374 --type Bug` is refused too, on GitHub and Azure Boards. Adding `--broken` to another work item isn't refused | `claude.rs`, `items.rs` |
| 5. A person takes the mark back | In `tmux`, `tj item edit '#374' --broken=false` answered `374` removes the label, and the next handoff starts. A wrong answer or piped input changes nothing | `processes.rs` |
| 8. Unreachable | With the fake `gh` failing the list, the handoff starts, exits 0 and prints the "couldn't check" line. The same when it fails the work item's own read, and the piece keeps no work item. With two trackers and one failing, the other's broken work item still refuses | `claude.rs` |
| Both trackers | GitHub is asked for open issues labelled `broken`, a pull request so labelled is left out, and a sub-issue's reply gives its parent. Azure Boards is asked for open work items tagged `broken`, and `System.Parent` gives the parent | `github.rs`, `azure.rs` |

- **`tj priority`** prints each part of [what `tj priority` shows](#47-what-tj-priority-shows) from a fake tracker and a database holding a waiting, a used and an unused refused start (`priority.rs`).
- **A task's words:** a refused task of 60 lines whose first line holds an escape sequence and U+202E prints as one cut line, both escaped, in `tj priority` and above the question in `tj priority allow` (`priority.rs`).
- **Unit tests beside the code:** each row of [the rule](#41-the-rule)'s tables; each row of a refused start's table in [a refused start and a go-ahead](#46-a-refused-start-and-a-go-ahead); which edits take back what stops work.
- **The `tmux` cases** run on Linux and macOS, as `processes.rs` does. Windows runs every refusal of `tj priority allow` and `tj item edit`, which need no terminal.

---

## 9. Running it

**Before it is used:** the build that holds step 1; a repository that lists `parts` and `needs` on its main branch and selects a tracker; and a `gh` or Azure sign-in. A repository that lists no parts isn't checked, and nothing changes for it.

1. **Before the pull request that builds step 2 merges,** on each machine: finish every unfinished request to create a work item with `tj item resolve`, and let pull-request waits and waiting handoffs finish. The store's layout changes, so TJ starts a new store.
2. **Merge it,** from a session as usual.
3. **Then close every session TJ opened on the machine,** the one that merged too, before the next session or handoff starts. That next start updates `tj`, and the new build can't start its store while an older session holds the old one.
   - Until the last one ends, each command that needs the store refuses to run, `tj review` and `tj handoff` among them, as on 23 Dec 2026.
4. **Start a session.** On Linux and macOS `tj` updates itself; on Windows it prints the `cargo install` command to run, as [keep TJentic current](../../docs/sessions/README.md#keep-tjentic-current) says.
5. **The first run of the new build** copies the store beside itself and starts an empty one, as [when the store is reset](../../docs/sessions/README.md#when-the-store-is-reset) says.
6. **Nothing is refused yet.** On 23 Dec 2026 no open issue of `tjentic/tjentic` carried the `broken` label. The check takes effect when a work item with every field is marked broken.

**Going back:** install the earlier build pinned to its commit and restore the store's copy, as [keep TJentic current](../../docs/sessions/README.md#keep-tjentic-current) says. Step 2 writes nothing to a tracker, so nothing there needs undoing.

---

## 10. Delivery

This design is one pull request, for Tommy's acceptance. The code is one more, from `main`, built in this order once the design is accepted:

| Step | Ships | Acceptance cases | State |
| --- | --- | --- | --- |
| 1 | Both trackers list the open work items marked broken, and a work item read back says its parent | "Both trackers" | Not started |
| 2 | The rule | Unit tests for [the rule](#41-the-rule) | Not started |
| 3 | `tj handoff --item`, the work item a piece keeps, the check, the refused start, the store's new tables | Done when 2, 3, 5 and 8 | Not started |
| 4 | `tj priority` and `tj priority allow` | Done when 4, and `tj priority`'s output | Not started |
| 5 | The refusal and the question in `tj item edit` | Done when 5's edits | Not started |
| 6 | The docs: [`docs/workflows`](../../docs/workflows/README.md), [`docs/items`](../../docs/items/README.md) and [`docs/architecture`](../../docs/architecture/README.md); the plan's gap, with the rows of [what an agent can still do](#5-what-an-agent-can-still-do) | The docs check | Not started |

That pull request marks this page Built. Steps 3 to 5 of the [requirements](requirements.md) get designs of their own.

---

## 11. Rust design checklist

| Decision | Answer |
| --- | --- |
| Crates | The existing package `tj` |
| Modules | `domain::priority`, which holds `Priority`, gains the check's model: `Start`, `Stopper`, `Refusal`, `Standing`, `Person`, `Verdict` and `Unchecked`. New `domain::priority::ports` holds `Refusals`. New `domain::priority::service` holds the check, `Start::admit`. New `sqlite::refusals` stores refused starts. New `cli::priority` runs `tj priority` and `tj priority allow`. New `cli::person` holds `Invocation::confirm`, which asks whether a person is at the terminal, for `cli::priority` and `cli::items` |
| Visibility | As the crate does: what the binary uses from the library is `pub`, and the rest is `pub(crate)` or private |
| Wiring | `cli::handoff` makes `--item` a `Reference`, reads the main branch's parts, `needs` and every listed tracker, builds each adapter as `cli::items` does, and calls `Start::admit` with them, the store and the clock before `Store::record_offer`. `cli::priority` calls `Invocation::confirm`, then `Refusal::allow`, then saves. `cli::items` calls it before an edit that `Found::releases` reports. `cli::priority` prints a handoff's words through `escape`'s `visible`, its one-line escape for text someone else controls, cut to 60 characters |
| Names | `Start` is what one handoff asks to start. `Stopper` is a broken work item that stops it. `Refusal` is a refused start. `Standing` is where a refusal stands. `Person` is who allowed one. `Verdict` is what the check found. `Unchecked` is a place it couldn't read. None has a category word |
| Values | `Start` holds the worktree, the handoff's words and the repository's needs. Where it has a work item it also holds its `Reference`, priority, needs and parent. `Stopper` holds a work item's `Reference`, `Priority` and `Title`, and the parts it shares with the start, at least one. `Person` holds the computer's account and name, unchecked. `--item` parses to a `Reference`, which exists, where the command reads it |
| Entities | `Refusal`, with a `TypedUuid<Refusal>` assigned before the store sees it, private fields and getters |
| Aggregates | `Refusal` owns its stoppers and its standing by value, and names the handoff that used it by `TypedUuid<Transfer>`. `handoff::Work` gains the work item it keeps, an `Option<Reference>` |
| State | `Standing` is `Waiting`, `Allowed { by, at }`, `Used { by, at, transfer, used_at }` or `Lapsed { by, at }`, a go-ahead not used. `Refusal::refuse_again` replaces a waiting refusal's stoppers, `allow` moves `Waiting` to `Allowed`, `spend` moves `Allowed` to `Used`, and `lapse` moves `Allowed` to `Lapsed`, as it does once a day has passed by the clock passed in. Each returns a result, and none leaves `Used` or `Lapsed` |
| Behaviour | `Start::stopped_by(&[Item])` is the rule, with the priority a direct sub-issue counts at. `Start::admit`, in `priority::service` as `Item::submit` is in the item's service, reads through the ports, applies the rule and moves the piece's refusal. `Refusal::covers(&[Stopper])` says whether a go-ahead still holds. `Found::releases(&Item)` says whether an edit takes back what stops work, for a work item with or without every field. `Invocation::confirm` is a method of the invocation, which holds the caller, and returns the `Person`. No free function |
| Events | None: the next handoff reads a go-ahead, and nothing is published |
| Ports | `Tracker` gains `open_broken`, the open work items marked broken, unchecked, and `Saved` gains `parent`, which `read` and `open_broken` fill. `Refusals` is TJ's store. Neither exists only to be mocked. The clock is passed in |
| Wire and row types | `github::issues` reads `parent_issue_url`. `azure` reads `System.Parent`, and gains the query for open work items tagged `broken`. `project` gains reading every tracker the main branch lists. `sqlite::refusals` owns its rows. No domain type derives serde |
| Storage | Diesel on SQLite. New tables `refusals` and `refusal_stoppers`, and `items` gains a nullable work item. The baseline under `migrations/` is rewritten and `schema.rs` regenerated, so each store starts again ([running it](#9-running-it)). `Store::record_offer` owns the one transaction that reads the work's refusal, records the handoff, keeps its work item and spends its go-ahead. Refusing and allowing each read and write the refusal in one transaction too. Failures map as today, with a go-ahead already spent, or a refusal changed since it was shown, as a conflict. Only a waiting refusal is ever deleted. `Refusal::restore` runs the live transitions |
| Error enums | `ports::BrokenError` for `open_broken`. `service::AdmitError`: the work item doesn't exist, the piece keeps another, or the store failed. One for each transition: `priority::RefuseError`, `AllowError`, `SpendError` and `LapseError`. `cli::person::ConfirmError`, for `Invocation::confirm`: in a session, under one, no terminal, or a wrong answer. A reference that doesn't parse keeps `tracker::ParseError`. A tracker TJ couldn't read is an `Unchecked` value, not an error |
| Panics | None new |
| Crates compared | **The account and computer name:** `sysinfo` 0.40.5 (30 Nov 2026, 2,460 dependents), already a dependency, with its `user` feature added, chosen; `whoami` 2.1.3 (11 Aug 2026, 514), a new crate for the same two values; `hostname` 0.4.2 (793) and `gethostname` 1.1.0 (393), the name only. **Parent processes:** `sysinfo`, as `runs_under` uses it today. **The question:** the standard library, as `cli::codex`'s trust question does; `dialoguer` 0.12.1 (7 Dec 2026, 2,539) and `inquire` 0.9.5 (15 Nov 2026, 1,177) draw richer prompts than one typed line needs |
| Tests | [The tests](#8-the-tests). Unit tests sit in the file they test. Integration tests are modules of `tests/it`, against real SQLite in a temporary folder and the suite's fake `gh`, Azure server and Kitty. No port is mocked |
| Toolchain | `sysinfo`'s `user` feature. No change to the edition, the toolchain pin, the features or the checks. No `unsafe` |

---

## 12. Open questions

None. Each decision in [does TJ start the work?](#1-does-tj-start-the-work) is made, and waits only for Tommy's acceptance.

---

## 13. Glossary

Affects, needs, priority, tracker and work item mean what the [requirements](requirements.md) and [`docs/items`](../../docs/items/README.md) say.

| Word | Meaning |
| --- | --- |
| Broken | A work item's mark that the parts it affects are broken now. A broken work item, on this page, is an open one with every field and that mark |
| Go-ahead | A person's permission for one refused start, kept whether or not it is used |
| Main branch | The repository's default branch, as this clone last fetched it |
| Part | A named piece of a repository, listed in its `parts` |
| Piece of work | What `tj handoff` tells apart by the worktree and its first argument: the task's words, or TJ's name for the piece |
| Refused start | TJ's record of one refusal of a handoff because of what is broken |
| Stops | A broken work item stops less important work that needs a part it affects: TJ refuses to start it |
| Task | A handoff that names no work item |
| The work | What one handoff starts: a work item's work, or a task |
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
- **Code, under `src/`:** `cli/handoff.rs`, `cli/items.rs`, `cli/codex.rs`, `escape.rs`, `project.rs`, `project/parts.rs`, `github/issues.rs`, `azure.rs`, `sqlite.rs`, `sqlite/schema.rs` and `sqlite/baseline.rs`.
- **Its domain, under `src/domain/`:** `item.rs` with its `handoff`, `ports` and `service`, `part.rs`, `priority.rs`, `session.rs` and `tracker.rs`.
- **Outside:** GitHub's API for `tjentic/tjentic`'s issue list, #602's sub-issues and #624, read with `gh`; crates.io for the crates compared.
