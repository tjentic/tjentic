# Design: the check when a session takes a work item

| Fact | Value |
| --- | --- |
| Status | Proposed, 24 Dec 2026. Tommy accepts the high-level design: "In 30 seconds" and [the decisions](#2-the-decisions). [What it builds on](#1-what-it-builds-on) checks his decisions it stands on |
| Level | Full ([blast radius and level](requirements.md#6-blast-radius-and-level)) |
| Requirements | [What comes first](requirements.md), accepted by Tommy on 19 and 20 Dec 2026. This page links them and doesn't repeat them |
| Work item | [#602](https://github.com/tjentic/tjentic/issues/602) |
| Scope | Step 2, the check: [done when](requirements.md#5-done-when) 2, 3, 4, 5 and 8, and [goals](requirements.md#2-goals) 2 to 5 |
| Code read | `main` at `14429e40`, 24 Dec 2026. The names it uses checked again at `33a7f20e`, 25 Dec 2026 |

### In 30 seconds

- **The principle.** A check belongs to the work item. TJ runs it when a session takes the item, however the session started: `tj claude`, `tj codex`, a handoff, or a session you opened yourself.
- **Taking.** A session takes a work item as it starts, `tj claude '#546'` or a handoff of #546, or later with TJ's tool `take_item`. TJ runs the item's checks, then records the session as its owner.
- **The check.** A take is refused while a more important open work item says a part this one needs is broken. Work that needs none of its parts is never held back.
- **A person allows one take** with a go-ahead: a mark on the work item, in its tracker. The take it lets through takes it off.
- **Where it falls short.** What an agent may not do, it must not be able to do. This design doesn't get there: a session that takes no work item isn't checked, nor is a subagent, and an agent can change work items with your sign-in.

---

## 1. What it builds on

Each concept and decision this design stands on, checked again on 24 and 25 Dec 2026. The concepts are recorded, with where each came from, in [`tjentic:concepts`](https://github.com/tjentic/standards/blob/main/plugins/tjentic/skills/conventions/concepts/SKILL.md) ([tjentic/standards#5](https://github.com/tjentic/standards/pull/5)).

### 1.1 Concepts and decisions it keeps

| It builds on | Whose, and when | Still right? | Evidence |
| --- | --- | --- | --- |
| "A handoff is just a new tab with a prompt", and nothing more | Tommy, 24 Dec 2026 | Yes | Nothing here is a handoff's own: a handoff that names a work item starts a session that takes it, as `tj claude ITEM` does |
| Any session can have a work item, however it was started | Tommy, 24 Dec 2026 | Yes | Three ways need no handoff today: an item filed for a session, `watch_pull_request` and `tj sessions link` ([owners](../../docs/items/README.md#list-open-items-and-their-owners)). Starting with one, and taking one later, are missing |
| Checks belong to the work item and run for whichever session takes it | An agent's wording, which Tommy confirmed on 24 Dec 2026: "yep exactly" | Yes | It is this design's principle |
| A more important broken work item holds back only work that needs a part it affects. Separate work is never blocked | Tommy, 24 Dec 2026 | Yes | [The rule](#52-the-rule) compares parts before priorities. On 24 Dec, #695 (P2) says `handoff` is broken: only less important work that needs `handoff` would wait for it |
| What is broken is read from the tracker each work item lives in, GitHub Issues or Azure Boards | Tommy, 24 Dec 2026, and his condition of 20 Dec 2026: each tracker an adapter behind one interface | Yes | The rule names no tracker, and both adapters sit behind the one interface step 1 built |
| TJ works anywhere a command runs, such as T3 Code. Nothing assumes a terminal | Tommy, 24 Dec 2026 | Yes | Taking, the check and the go-ahead need no tab, and nobody types an answer at a terminal |
| A subagent that no check sees is a gap to record, not an outcome to accept | Tommy, 24 Dec 2026 | Yes | [Where it falls short](#6-where-it-falls-short) and the plan record it |
| What an agent may not do, it must not be able to do | Tommy, 23 Dec 2026, on [#612](https://github.com/tjentic/tjentic/issues/612) | Yes, and not met | [Where it falls short](#6-where-it-falls-short) says where, and what would close each gap |
| A tab owns one item, and the item's work stays in that tab. Separate work goes to a tab of its own | Tommy, 2 and 3 Dec 2026 ([vision §3](../../VISION.md#3-principles)) | Yes, half built | TJ records one owner for an item, on this machine only ([owners](../../docs/items/README.md#list-open-items-and-their-owners)). It doesn't stop a session owning several: an item filed for it adds one. [Decision 3](#2-the-decisions) refuses a second item through the new ways, and [#265](https://github.com/tjentic/tjentic/issues/265) brings the rest |
| Priorities P1 to P3. A work item affects and needs parts, and a repository's `needs` count for all its work | Tommy, 19 and 20 Dec 2026 ([requirements](requirements.md#7-open-questions)) | Yes | Built in [#611](https://github.com/tjentic/tjentic/pull/611). Nine open work items here carried `broken` on 24 Dec |
| A direct sub-issue of a broken work item counts as work on it | Tommy, 20 Dec 2026 | Yes | GitHub's reply for #624 names its parent, #602 (read 24 Dec) |
| When a tracker can't be reached, work starts and TJ says so (D11) | Tommy, 19 Dec 2026 | Yes | An outage mustn't stop work. An agent can cause one for its own take, which [where it falls short](#6-where-it-falls-short) lists |
| Agents mark work items, and a person can overrule them | Tommy, 19 Dec 2026 | Yes | [Decision 6](#2-the-decisions) |
| One `broken` mark for the whole work item (D4) | An agent's proposal, which Tommy accepted on 20 Dec 2026 | Yes | Built in #611 as the label or tag `broken` |
| A go-ahead is recorded in TJ's database (D9) | An agent's proposal, which Tommy accepted on 20 Dec 2026 | No | A new table starts every machine's store again, which waits until each open session closes ([#641](https://github.com/tjentic/tjentic/issues/641)), and only one machine sees it. [Decision 5](#2-the-decisions) asks Tommy to replace it. It stands until he does |

### 1.2 What Tommy's newer words replace

| Earlier decision | Tommy's newer words | What this design does |
| --- | --- | --- |
| D7: the check runs in `tj handoff`, before the handoff is recorded. An agent's proposal, accepted 20 Dec 2026 | A handoff is just a new tab with a prompt, and checks belong to the work item (24 Dec 2026) | The check runs wherever a take is asked for ([decision 1](#2-the-decisions)) |
| A session starts on a work item only through a handoff, whose recipient becomes the owner. Never decided: TJ was built so, from [#168](https://github.com/tjentic/tjentic/pull/168) on 2 Dec 2026 | Any session can have a work item, however it was started (24 Dec 2026) | `tj claude ITEM` and `take_item` take one, and a handoff's launch takes its item as `tj claude ITEM` does ([decision 2](#2-the-decisions)) |
| A session opened with `tj claude` or `tj codex` isn't refused: it names no work, and TJ can't see work typed into it. Tommy, 20 Dec 2026 | Any session can have a work item (24 Dec 2026) | A session that takes a work item is checked, and can be refused. One that takes none still isn't refused |
| "Stops mistakes, not forgery" is enough for "only a person allows", until TJ's own view or its GitHub App. Tommy, 20 Dec 2026 | What an agent may not do, it must not be able to do (23 Dec 2026) | Each way round is a gap with what closes it, in [where it falls short](#6-where-it-falls-short) and the plan. None is an accepted outcome |
| D8: a person is told from an agent by the clients' variables, the parent processes and a question at a terminal. An agent's proposal, accepted 20 Dec 2026 | Nothing assumes a terminal (24 Dec 2026) | The question goes. The variables and the parent processes stay ([decision 5](#2-the-decisions)) |
| D15: a new session gets its work item's design in TJ's instructions. An agent's proposal, accepted 20 Dec 2026 | Any session can have a work item (24 Dec 2026) | Nothing in step 2. A session that takes its item with `take_item` already has its instructions, so step 5's design brings the design with every take |

---

## 2. The decisions

Each row is for Tommy to decide, and holds what I recommend. [Options considered](#7-options-considered) has every option behind it.

| # | Decision, as recommended | The simpler option it rejects, and why | What it affects |
| --- | --- | --- | --- |
| 1 | **The check runs where a take is asked for,** before anything starts or is recorded: in `tj claude ITEM`, in a handoff of ITEM before its tab opens, and in `take_item`. It replaces D7 | The new session checks itself as it starts. A handoff's refusal would then show in a tab the agent that asked can't see | Control: what a session may take |
| 2 | **A session takes a work item as it starts, `tj claude ITEM` or `tj codex ITEM`, or later with TJ's tool `take_item`.** Every way a session becomes an owner today runs the same check. The owner stays where TJ records it today, on this machine | One way. At the start only, a session opened without an item could never take one. The tool only, every session would start unchecked | What you see: one argument and one tool. No new table |
| 3 | **One work item, one session.** Both new ways refuse a work item another session owns, and `take_item` refuses a session that already has one: separate work goes to a tab of its own ([vision §3](../../VISION.md#3-principles)) | Taking any item, as filing one for a session does today. One item's work would then be in two tabs, or two items' work in one | Control: who owns what |
| 4 | **"More important" is a higher priority:** P1, then P2, then P3, then none. A direct sub-issue of a broken work item counts at that item's priority | Any broken work item holds back whatever needs its part. Two faults that need each other's parts would then hold each other back for good | Control |
| 5 | **A go-ahead is a mark on the work item, in its tracker:** the label or tag `go-ahead`. A person adds it there, or with `tj priority allow ITEM` outside a session. The take it lets through takes it off. It replaces D9, and D8's question at a terminal | No go-ahead, which [done when 4](requirements.md#5-done-when) rules out. D9 isn't simpler: a new table starts every machine's store again ([#641](https://github.com/tjentic/tjentic/issues/641)), and one machine sees it. **It gives up:** an agent can add the mark with one `gh` command, as it can already remove `broken` | Control. Shared data: one mark in the tracker. No store starts again |
| 6 | **In or under a session, TJ's own commands don't lift a hold:** `tj priority allow`, and a `tj item edit` that removes a broken mark, lowers a broken work item's priority or drops a part it affects | `tj item edit` stays open to agents. A refused agent would then lift every hold with TJ's own command and no person | Control. What you see: an agent's such edit is refused |

On the day this ships here, #641 (P1) says `review` is broken, and every change here needs `review`. Only P1 work and #641's direct sub-issues can then be taken, until #641 closes, its mark comes off or you give a go-ahead ([running it](#10-running-it)).

---

## 3. A worked example

In a repository whose settings say `needs = ["review", "ci"]`, so every change there needs its review and its CI:

1. **An agent files a fault.** `tj item create --title "Re-reviews never settle" --type Bug --priority P1 --affects review --broken --needs ci --owner none …` creates #374.
2. **Tommy starts a session on a rename.** `tj claude '#546'`. #546 is P2.
   - Every change here needs `review`, and #374 is more important and says it is broken, so TJ refuses. No client starts and no owner is recorded.

   ```text
   tj: #546 isn't taken. #546 (P2) needs review, as every change here does, and #374 (P1)
   says review is broken: Re-reviews never settle. #374 comes first.
   A person can allow this one take: `tj priority allow '#546'`, run outside any session.
   Tell them; don't work around it.
   ```

3. **A running session that owns no work item asks for it.** Its agent calls `take_item` with `#546`, and the tool's result is the same refusal.
4. **Another agent hands it off.** `tj handoff '#546' --next "Rename the parser module" --title "Parser rename" --lane L4 --reason "Specified rename"` prints the same refusal. No tab opens.
5. **The fix starts.** `tj claude '#374'` starts, and so does a session on #700, a P3 sub-issue of #374.
   - #560, a P1 work item, is taken too: #374 isn't more important than it.
6. **Separate work starts.** #391 (P2) says `docs` is broken. #610 (P3), which needs `docs`, is refused because of it.
   - #391 never holds back a work item that doesn't need `docs`, whatever its priority.
7. **Tommy allows the rename once.** He adds the label `go-ahead` to #546 in GitHub, or runs:

   ```text
   $ tj priority allow '#546'
   #546 (P2) "Rename the parser module" is held back by:
     #374 (P1), which says review is broken: Re-reviews never settle
   #546 now carries a go-ahead. Its next take goes through and takes the go-ahead off.
   ```

   - The agent calls `take_item` again. TJ takes the label off #546, and the session owns it.
   - Another session's take of #551 is still refused: the go-ahead was #546's.
8. **GitHub can't be reached.** A take goes through, and prints:

   ```text
   tj: couldn't check what is broken in tjentic/tjentic: GitHub couldn't be reached. #546 is taken.
   ```

9. **#374's fix merges and #374 closes.** Nothing is refused.

---

## 4. What is inside and outside

| Inside step 2 | Outside it |
| --- | --- |
| Taking a work item at the start of a session, and with `take_item` | A session that takes no work item: not checked. Step 3 shows it what is broken |
| The check, in every way a session becomes an owner | A client's own subagents: TJ doesn't start them ([where it falls short](#6-where-it-falls-short)) |
| One work item, one session, in the two new ways | The same in the older ways, which let a session own several today ([#265](https://github.com/tjentic/tjentic/issues/265)). Who may take an item from its owner ([#677](https://github.com/tjentic/tjentic/issues/677)), and owners seen from another machine ([#642](https://github.com/tjentic/tjentic/issues/642)) |
| The go-ahead, and `tj priority allow` | Listing what is broken, and what waits on it: step 3, with what a session shows ([goal 6](requirements.md#2-goals)) |
| The refusals in `tj item edit` from a session | Other repositories' broken parts: step 4. The design that comes with a work item: step 5 |
| | How a handoff opens its tab and passes its prompt |
| | Other checks on a take, such as a session's own unmerged pull requests ([#345](https://github.com/tjentic/tjentic/issues/345)): each joins the take as one more check |

What it talks to:

| It talks to | How | For |
| --- | --- | --- |
| The main branch | Git, on this machine | The repository's `parts` and `needs` in `.tjentic/config.toml`, and its trackers in `.tjentic/tracker.toml` |
| A tracker: GitHub Issues or Azure Boards | The tracker interface step 1 built, with your own sign-in | Reads the work item taken and the open work items marked broken. Writes one mark: the go-ahead |
| TJ's database | SQLite, as today | The owner, in the record that holds owners today. No new table |
| The client | As `tj claude` and `tj codex` start it today | The session that owns the work item |

---

## 5. The plan

How the check decides a take, once the work item is [free to take](#51-taking-a-work-item):

```mermaid
---
config:
  markdownAutoWrap: false
  flowchart:
    wrappingWidth: 400
---
flowchart TB
    start(["A session is to<br>take a work item"])
    read{"Could TJ read the work items?"}
    warn["TJ says what it couldn't check"]
    broken{"Does an open work item say a<br>part this one needs is broken?"}
    takes("The session owns the work item")
    higher{"Is that work item more<br>important than this one?"}
    allowed{"Does this work item<br>carry a go-ahead?"}
    spend["TJ takes the go-ahead off"]
    refuse("TJ refuses, naming the<br>broken work item and how<br>a person allows the take")

    start --> read
    read -->|"no"| warn
    read -->|"yes"| broken
    warn --> takes
    broken -->|"no"| takes
    broken -->|"yes"| higher
    higher -->|"no"| takes
    higher -->|"yes"| allowed
    allowed -->|"yes"| spend
    allowed -->|"no"| refuse
    spend --> takes
```

<details>
<summary>Diagram spec</summary>

```toml
kind = "decision-flow"
start = { text = "A session is to take a work item", then = "read" }
questions.read = { text = "Could TJ read the work items?", answers = { no = "warn", yes = "broken" } }
questions.broken = { text = "Does an open work item say a part this one needs is broken?", answers = { no = "takes", yes = "higher" } }
questions.higher = { text = "Is that work item more important than this one?", answers = { no = "takes", yes = "allowed" } }
questions.allowed = { text = "Does this work item carry a go-ahead?", answers = { yes = "spend", no = "refuse" } }
steps.warn = { text = "TJ says what it couldn't check", then = "takes" }
steps.spend = { text = "TJ takes the go-ahead off", then = "takes" }
outcomes.takes = { text = "The session owns the work item" }
outcomes.refuse = { text = "TJ refuses, naming the broken work item and how a person allows the take" }
```

</details>

### 5.1 Taking a work item

A session **takes** a work item when it becomes its owner. TJ runs the item's checks first, and records the owner only when none refuses. Step 2 brings one check: what is broken.

| A session takes a work item by | Who asks | A refusal shows in | The owner is recorded |
| --- | --- | --- | --- |
| `tj claude ITEM` or `tj codex ITEM`, new | You, wherever a command runs | The command's output. No client starts | When the client records the session: Claude as it starts, and Codex as below |
| `take_item`, new | The agent of a running session | The tool's result | At once |
| A handoff that names work items: `tj handoff ITEM --next …`, also with `--to` | An agent or you | `tj handoff`'s output. No tab opens and nothing is recorded | When the recipient's client records its session, as today |
| An item filed for a session, with `--owner self` or a session's ID | Whoever files it | The result of filing. The item is filed with no owner | At once |
| `watch_pull_request` | The agent | The tool's result. No wait is registered | At once |
| `tj sessions link`, as owner | You | The command's output | At once |

- **One take, one check.** TJ checks when the take is asked for, and never again for that take. The tab a handoff opens, and `tj handoff --retry`, finish a take already checked.
- **An owner takes nothing.** A session that already owns the item isn't checked: `tj recover`, and a second `take_item` or `watch_pull_request` on the same item.
- **No item, no check.** `tj claude` with no ITEM starts as today, and so does a handoff whose words name no work item to take.
- **ITEM** is one work item, written as `tj item show` reads one: `#546`, `546`, its URL, or `provider:scope:id`. A handoff may name several, as today: each is checked, and one refusal refuses the handoff.
- **One work item, one session.** The two new ways refuse a work item another session owns, naming the owner and the `tj recover` that reopens it.
  - `take_item` refuses a session that owns a work item, or was started with one, naming it: separate work goes to a tab of its own ([vision §3](../../VISION.md#3-principles)).
  - Once TJ records that the session no longer owns it, as when the pull request it waits for merges, the session can take another.
  - The older ways keep today's rule ([owners](../../docs/items/README.md#list-open-items-and-their-owners)), until [#265](https://github.com/tjentic/tjentic/issues/265).
- **A new Codex session.** TJ finds a new Codex thread only after Codex exits, so until then its launch holds the take, and the tab shows the item from the start.
  - The owner is recorded when Codex exits, or at the first `take_item` or `watch_pull_request` on that item from the launch's first conversation, with no second check.
  - A handoff's Codex recipient takes its item this way today ([hand off a task](../../docs/workflows/README.md#hand-off-a-task)).
- **The agent is told.** TJ's own instructions to a session, which both clients get as it starts, name the work item it took, with its title and address. `take_item`'s result does the same.
- **The tab's name** starts with the item once the session owns it, as [session names](../../docs/sessions/README.md#session-names) says.
- **A repository that lists no parts** has no check: the take only records the owner, and no tracker is asked what is broken.

### 5.2 The rule

Below, a **broken work item** is an open one that has every field and is marked broken. One missing a field holds nothing back, as step 1 decided.

What a work item being taken is compared by:

| The work item taken | The priority it counts at |
| --- | --- |
| Has a priority | Its own |
| Has no priority | None: below P3 |
| Is a direct sub-issue of a broken work item | That work item's, when it is higher than its own |

The parts it needs are its own needs and the repository's `needs`.

A broken work item **holds a take back** when both are true:

1. **A part it affects is one the work item taken needs.**
2. **Its priority is higher than the one the work item taken counts at.**

With `needs = ["review", "ci"]`, #374 at P1 breaking `review`, #400 at P2 breaking `ci`, and #391 at P2 breaking `docs`:

| The work item taken | Counts at | What happens |
| --- | --- | --- |
| #374, and #560, another P1 work item | P1 | Taken |
| #700, a P3 direct sub-issue of #374 | P1 | Taken |
| #400, and #546, another P2 work item | P2 | Refused because of #374 |
| #610 (P3), which also needs `docs` | P3 | Refused because of #374, #400 and #391 |
| A work item with no priority | Below P3 | Refused because of #374 and #400 |

Why each holds:

- **Only what is written down.** The rule reads the work items and the repository's settings, and nothing else ([goal 3](requirements.md#2-goals)).
- **Parts first.** A broken work item that affects no part the work needs never holds it back, whatever the priorities.
- **A broken work item never holds back its own fix.** Its priority isn't higher than its own, nor than a direct sub-issue's, which counts at it.
- **A more important fault comes first.** #400's fix needs `review`, as every change does, so it waits for #374: P1 "comes before everything else" ([priorities](requirements.md#7-open-questions)).
- **No deadlock.** Only a higher priority holds back, so the most important broken work item and its direct sub-issues are always taken.
- **Direct sub-issues only.** A sub-issue of a sub-issue counts at its own priority (Tommy, 20 Dec 2026).

### 5.3 What TJ reads

In this order, stopping as soon as the answer is known. Only steps 2 and 3 send a request:

1. **The repository's parts and `needs`,** from the main branch, as `tj item create` reads its parts today. No parts: nothing more is read.
2. **The work item taken,** from its tracker: its priority, needs, parent and marks. The parent comes in the same reply: GitHub's `parent_issue_url`, or Azure Boards' `System.Parent`.
3. **The open work items marked broken,** from each tracker the main branch lists in `.tjentic/tracker.toml`, unless the work item needs no part.
   - **GitHub Issues:** the repository's issue list, filtered to open issues with the label `broken`, 100 at a time. One reply holds each issue's type, labels and priority. Pull requests in it are left out.
   - **Azure Boards:** one query for open work items tagged `broken`, of the types the settings map, then one read of their fields.

Both settings are read from the main branch, not the checkout, so a branch can't loosen its own check.

### 5.4 When TJ can't read

| What fails | What TJ does |
| --- | --- |
| A tracker's list of broken work items: no network, a server error, no sign-in, a request limit, no answer in a minute | The take goes ahead, with one line for that tracker. Broken work items read from another tracker still count |
| The read of the work item taken, for any of those reasons | The take goes ahead, with one line. TJ can't compare a priority it didn't read |
| The tracker says the work item doesn't exist, or it is a pull request's number | Refused, naming it: a mistyped reference isn't an outage |
| The work item is closed | Taken like any other: TJ checks what is broken, not whether the work is finished |
| This repository's `.tjentic/config.toml` or `tracker.toml` doesn't read | Refused, with the error, as `tj item create` does: it is a local mistake |

- **TJ refuses only on what it read.**
- **One failure per tracker.** Once a tracker fails, TJ asks it nothing more in that take, so a tracker that doesn't answer costs one wait of at most a minute.

### 5.5 A go-ahead

A **go-ahead** is a person's permission for one take of one work item. It is a mark on that work item in its tracker: the label `go-ahead` in GitHub Issues, the tag `go-ahead` in Azure Boards.

- **A person gives it** in the tracker's own pages, on any device, or with `tj priority allow ITEM`.
- **`tj priority allow ITEM`** reads what holds the work item back now, prints it and adds the mark, creating the label where the repository lacks it. When nothing holds the work item back, it adds nothing and says so.
- **In or under a session it refuses,** adding nothing ([who is asking](#56-lifting-what-holds-work-back)). A refused take names only this command, never the mark.
- **A take uses it.** When a broken work item would hold the take back and the work item carries a go-ahead, TJ takes the mark off, and then the take goes through.
- **One go-ahead, one take.** TJ lets the take through only once the mark is off. When it can't take it off, or finds it already gone, the take is refused.
- **Several items.** A handoff that names several takes go-aheads off only once no item of it is refused.
- **An edit keeps it.** The mark isn't one of the work item's fields, so `tj item edit` leaves it where it is.
- **Who allowed it** is in the tracker's own history of the work item: who added the mark, and when. That names an account, which an agent's shell shares ([where it falls short](#6-where-it-falls-short)).
- **A take that nothing holds back** leaves a go-ahead where it is. The tracker's own list of the mark finds each one, so a person can take off one nobody used.

### 5.6 Lifting what holds work back

Agents mark work items, and a person can overrule them (Tommy, 19 Dec 2026). So these are a person's, and TJ's own commands refuse them in or under a session:

- `tj priority allow`;
- for an open work item marked broken, a `tj item edit` that removes its broken mark (`--broken=false`), lowers its priority, or drops a part it affects.

How TJ tells who is asking:

- **In a session:** Claude Code and Codex set variables in every command they run, which `tj` already reads to know who calls it.
- **Under a session:** one of the command's parent processes is the `tj` that started a session the database records as running, matched by process ID and start time. This catches the variables being removed.
- **A person** runs the same command anywhere else, or changes the work item in the tracker's own pages. Nobody is asked a question.

Marking a work item broken, raising a priority and adding a part stay open to agents.

---

## 6. Where it falls short

Tommy, 23 Dec 2026, on [#612](https://github.com/tjentic/tjentic/issues/612): "anything that you cant do you shouldnt be able to do by THE INVARIANT, if you can technically do it then tjentic is broken."

**Step 2 doesn't meet that.** It refuses a session that takes a work item through TJ. An agent runs as your account, with your sign-ins, and TJ sees neither what a session works on nor what a client's own subagent is given.

| What an agent can still do | After step 2 | What would close it |
| --- | --- | --- |
| Work in a session that took no work item, or hand off a prompt that names none | Not checked: no work item, so no check | TJ's own view, which sees the first prompt, or TJ checking where it sees the work: at `tj review` and the merge, a pull request's work item is one its session took ([#62](https://github.com/tjentic/tjentic/issues/62)) |
| Give work to a client's own subagent | Not checked: the client starts it, so TJ sees no take | TJ starting subagents itself, and a delegation naming its work item ([core steps 5](../core.md#65-step-5-delegation-on-codex-and-tj-open) and [7](../core.md#67-step-7-claudes-own-screen-claude-delegation-and-the-acp-subagent-view)) |
| Take one work item and do another's work: a P1 item, or the broken one | Works: TJ can't tell what work a session does | The same check at `tj review` and the merge, and a review that reads the change against its work item's design, which step 5 of the requirements brings |
| Run `tj priority allow`, or a `tj item edit` that lifts a hold, from its session | Refused | Nothing more |
| Own a second work item: file one for its session, or wait on another item's pull request | Works, as today. `take_item` refuses it | [#265](https://github.com/tjentic/tjentic/issues/265), which refuses it in every way |
| Add a go-ahead with `gh`, `az` or `curl`, or run `tj priority allow` from a process it starts outside its session's process tree | Works | A go-ahead counted only when given through TJ's own view, which takes your keys ([core step 9](../core.md#69-step-9-tjs-own-view-for-your-main-claude-conversation)), or TJ's GitHub App, whose key agents never hold ([#192](https://github.com/tjentic/tjentic/issues/192)) |
| Remove a broken mark, or lower a broken work item's priority, with `gh`, `az` or `curl` | Works | TJ counting only changes made through its App |
| Restate its own work through TJ: a higher priority, fewer needs, or a new sub-issue of the broken work item | Works | Not designed. Agents state these fields at creation ([goal 1](requirements.md#2-goals)), so TJ can't refuse every change of them. The plan's gap ends only when such a change lifts no refusal without a person |
| Commit a change of `needs` to its clone's main branch | Works | Reading the settings from the hosting service, not the clone |
| Make a tracker unreadable for its own take, such as with a wrong token in its shell | Works: the take goes ahead with the warning | Telling an outage from a sign-in the command itself changed |
| Replace `tj` with a build that doesn't check, or write TJ's database | Works | The check kept where your account's shell can't write, which the App gives and a local file can't |

- **None of these is an accepted outcome.** The [plan](../../plans/migration/PLAN.md#core-rebuild) holds each as a gap with its acceptance case, in four entries: only a person allows a refused start, a session that takes no work item, a client's own subagent, and what an agent's shell can change. [#265](https://github.com/tjentic/tjentic/issues/265) holds a second work item.
- **What step 2 gives:** a session that takes a work item is refused while a more important fault needs fixing first, and the agent that then runs the command the refusal names is refused again.
- **What shows a forged go-ahead afterwards:** the tracker's history of the work item, which an agent can't rewrite.
- **Closing the broken work item isn't in the table.** It lifts the refusal whoever closes it ([done when 5](requirements.md#5-done-when)), so an agent that merges the fix unblocks the work.

---

## 7. Options considered

<details>
<summary>Where does the check run? (decision 1)</summary>

| Option | What happens | Decision |
| --- | --- | --- |
| Where a take is asked for, before anything starts or is recorded | Every session is checked alike, and a refusal shows to whoever asked | Chosen |
| In `tj handoff` only (D7) | A session started any other way is never checked, and the handoff needs an option to name its work item | Rejected: Tommy, 24 Dec 2026 |
| Only when the new session starts | One place, but a handoff's refusal shows in a tab the agent that asked can't see | Rejected |
| When a session first edits a file | TJ sees no edit: it runs the clients unmodified, without hooks | Rejected |
| Also at `tj review` and the merge | It would catch work that took no work item | Not in this step: the requirements name starting and taking over. It is what closes that gap |

</details>

<details>
<summary>How does a session take a work item, and where is its owner recorded? (decision 2)</summary>

| Option | What happens | Decision |
| --- | --- | --- |
| At the start, `tj claude ITEM`, and later, `take_item` | Any session can have a work item, however it started | Chosen |
| At the start only | A session you opened without an item, or one that finishes its item, can never take one | Rejected |
| The tool only | Every session starts unchecked, with a tab that names no item | Rejected |
| `tj handoff --item` | Only a handoff gives a session its work item | Rejected: Tommy, 24 Dec 2026 |
| TJ reads the item from the first prompt or the branch's name | "Review the PR for #150" isn't work on #150 | Rejected: a guess ([goal 3](requirements.md#2-goals)) |
| The owner in TJ's database on this machine, as today | No new table. Another machine doesn't see it | Chosen |
| The owner as the tracker's assignee | Every machine sees it, but an assignee is your account, not a session, since agents use your sign-in | Not in this step: [#642](https://github.com/tjentic/tjentic/issues/642) is Tommy's question |

</details>

<details>
<summary>May a session take a work item another session owns, or a second one? (decision 3)</summary>

| Option | What happens | Decision |
| --- | --- | --- |
| The two new ways refuse an item another session owns, and `take_item` refuses a session that has one | One item's work stays in one tab, and separate work goes to a tab of its own | Chosen: [vision §3](../../VISION.md#3-principles) |
| Either way takes any item, as filing one for a session does today | Nothing new to refuse, but one item's work can be in two tabs, or two items' work in one | Rejected: the vision rules out both, and asks TJ to refuse, not to instruct |
| The new ways take the item from its owner, as `watch_pull_request` and `tj sessions link` do | A session can take over work another is doing | Rejected: who may take an item from its owner is [#677](https://github.com/tjentic/tjentic/issues/677)'s |
| Every way refuses a second item, the older ones too | Filing an item for a session that has one, and waiting on another item's pull request, are refused as well | Not in this step: [#265](https://github.com/tjentic/tjentic/issues/265) |

</details>

<details>
<summary>What does "more important" mean, and what of equal priority and sub-issues? (decision 4)</summary>

Tommy, 23 Dec: "if its a p2, and it still affects lots of other code, we should work on that over say a p3 ... but the p2 affects something else that needs to be done first".

| Option | What happens | Decision |
| --- | --- | --- |
| A higher priority holds back; the same priority doesn't | A broken P2 holds back P3 work that needs its part, and P1 and P2 work goes on | Chosen |
| Any broken work item holds back whatever needs its part | Two broken work items that need each other's parts hold each other back for good | Rejected: neither is "more important" |
| Only P1 holds back | A broken P2 holds nothing back | Rejected: Tommy's P2 comes before the P3 that needs what it affects |
| Rank by how much it affects, such as how many parts | TJ decides importance by counting | Rejected: the person states importance as the priority |
| A direct sub-issue counts at its parent's priority, when that is higher | The fix of a P1 fault starts whole, whatever priority its sub-issues were filed at | Chosen: [done when 3](requirements.md#5-done-when) |
| A sub-issue counts at its own priority, and only its parent can't hold it back | #700, a P3 sub-issue of P1 #374, waits for P2 #400, whose fix waits for #374, which waits for #700 | Rejected: a deadlock only a person ends |
| A work item with no priority counts as P3 | A P3 fault in a part every change needs holds back nothing nobody ranked | Rejected: to rank work, give it a priority |

</details>

<details>
<summary>Where does a go-ahead live, and how is a person told from an agent? (decision 5)</summary>

| Option | What happens | Decision |
| --- | --- | --- |
| A mark on the work item in its tracker, added there or by `tj priority allow` outside a session | No table. Every machine sees it, a store that starts again keeps it, and it needs no terminal. An agent can add it with your sign-in, as it can remove `broken` | Chosen |
| TJ's database, allowed by a typed answer at a terminal (D8 and D9) | An agent has to forge a terminal, not run one `gh` command. A new table starts every machine's store again, which waits until each open session closes ([#641](https://github.com/tjentic/tjentic/issues/641)). It needs a terminal, one machine sees it, and a reset loses it | Rejected, for Tommy to confirm: removing `broken` with `gh` lifts the same refusal either way |
| A file in TJ's state folder | No store starts again. One machine sees it, and an agent can write it | Rejected: a second place for TJ's state |
| A comment on the work item | The same reach as a mark, but TJ would read its meaning from text | Rejected: a mark has one meaning and the tracker's search finds it |
| No go-ahead: a person changes a priority or takes off a broken mark | Nothing to build, but the change stays after the one take | Rejected: [done when 4](requirements.md#5-done-when) |
| A period, such as an hour | It covers more than one take | Rejected: [done when 4](requirements.md#5-done-when) |
| The system's own sign-in question, such as polkit or UAC | The agent can't answer it, but it needs a privileged helper on each system and shows nothing over SSH | Rejected: `tj`, which reads the answer, is a program the agent can replace |
| A command that also lists what is broken and every go-ahead, `tj priority`, in this step | One more command, which [goal 6](requirements.md#2-goals) asks for | Not in this step: listing is step 3's. The tracker's own lists of each mark show both meanwhile |

</details>

<details>
<summary>Can TJ's own commands lift what holds work back, from a session? (decision 6)</summary>

| Option | What happens | Decision |
| --- | --- | --- |
| In or under a session, `tj priority allow` and a `tj item edit` that lifts a hold are refused | A person lifts what an agent marked | Chosen: [done when 5](requirements.md#5-done-when) says a person removes the mark |
| `tj item edit` stays open | A refused agent runs `tj item edit '#374' --broken=false`, and the fault holds nothing back in any session | Rejected: a mistake TJ can see and prevent |
| A person's own edit asks a typed question | A script started outside a session's process tree is asked too | Rejected: it assumes a terminal |
| Also refuse raising the work's own priority, dropping its needs or filing a sub-issue | Agents can't state a work item's fields | Rejected: they state them at creation ([goal 1](requirements.md#2-goals)), and TJ can't tell an honest change from a dodge |

</details>

<details>
<summary>Is a session with no work item checked?</summary>

| Option | What happens | Decision |
| --- | --- | --- |
| Not checked. Step 3 shows it what is broken | A session works as today until it takes a work item | Chosen: Tommy's decision of 20 Dec 2026 still holds for it |
| Counted as work below every priority that needs the repository's `needs` | A new kind of work with a rule of its own, and every plain `tj claude` is refused while a part every change needs is broken | Rejected: Tommy, 20 Dec 2026 |
| Refused: every session needs a work item | No work escapes the check | Not this step: [#62](https://github.com/tjentic/tjentic/issues/62) makes it each repository's choice (Tommy, 1 Dec 2026) |

</details>

<details>
<summary>Where does TJ read what is broken, and which settings choose the trackers?</summary>

| Option | What happens | Decision |
| --- | --- | --- |
| Each tracker's list of open work items marked broken, at every take | One request a tracker; a change counts at the next take | Chosen |
| The tracker's search | Search is indexed late, so a new mark can be missed | Rejected |
| A copy in TJ's database that the background runtime refreshes | No request at a take, but a closed work item keeps refusing until the next refresh, and it is a new table | Rejected |
| Every tracker the settings list | A fault filed in a second tracker still holds work back | Chosen |
| Only the default tracker | That fault holds nothing back | Rejected |
| Settings from the main branch | A branch can't switch its own check off | Chosen, as step 1 reads parts |
| Settings from the checkout | Deleting the tracker on a branch skips the check | Rejected |

</details>

---

## 8. What could go wrong

| Risk | What is done about it |
| --- | --- |
| An agent gets round the check on purpose | Not prevented. [Where it falls short](#6-where-it-falls-short) lists each way and what would close it, and the plan keeps the gaps |
| Agents mark work items broken too freely | Nine open work items here carried `broken` on 24 Dec, four of them P3. Only a higher priority holds back, so a P3 mark holds back only work with no priority. The tracker's list of the mark shows them, and a person takes a mark off |
| One P1 fault in a part every change needs holds back nearly all work | As the requirements intend: P1 comes before everything else. A person gives a go-ahead, lowers the priority or takes the mark off |
| Every take waits on a tracker | One request for the work item, and one or two for each tracker's list. None where the repository lists no parts, or the session already owns the item. A tracker that fails once, or limits requests, isn't asked again in that take, which goes ahead with the warning |
| A check that couldn't read goes unnoticed | The take prints a line for each tracker. Nothing collects them: TJ has no alerting |
| A go-ahead is used, and the session then fails to start, or a handoff's later go-ahead can't be taken off | The go-ahead is gone, so the next take is refused and a person gives another. One go-ahead never covers two takes |
| A go-ahead nobody used stays on the work item | The tracker shows it there, and its list of the mark finds every one. It lets through that item's next held-back take, whatever is broken then, until a person takes it off |
| Two takes of one work item at once | The first to take the go-ahead off goes through, and the other is refused: GitHub says the label is gone, and Azure Boards refuses a write to an older revision |
| A write loses good data | TJ's only writes are adding and taking off the go-ahead, and the tracker's history keeps both. Azure Boards holds all tags in one field, so TJ writes it with the work item's revision: a tag someone adds meanwhile fails the write, and isn't lost |
| A work item breaks a part after a session took work that needs it | That session goes on: the check runs at the take, as [done when 2](requirements.md#5-done-when) asks. Step 3 shows each session what is broken |
| A session that worked without taking its work item calls `watch_pull_request` | It is the first time TJ sees the item, so the take is checked there, and a refusal registers no wait. The pull request itself isn't stopped: the first gap in [where it falls short](#6-where-it-falls-short) |
| An item is filed for a session and its take is refused | The item is filed with no owner, and the result says why. `tj item list --unowned` shows it |
| A session's work item is never closed out, so `take_item` refuses it every other item | Separate work starts in a session of its own, as the vision asks. `tj sessions link` moves the old item to another owner |
| A session started outside its repository calls `take_item` | Refused, saying the folder selects no tracker, as `create_item` is today: both read the folder the session started in. [#633](https://github.com/tjentic/tjentic/issues/633) changes both |
| A person runs `tj priority allow` inside a session, such as from Claude Code's `!` line | Refused like an agent's. They run it in another shell, or add the mark in the tracker |
| A client's subagent calls `take_item` | It is checked like any take. Claude's subagents call as their session. A Codex subagent is a thread of its own, so the item is then its own, not its session's: part of the subagent gap in [where it falls short](#6-where-it-falls-short) |
| Another session takes the item between a start's check and its client recording the session | The first owner keeps it, and the later session is told it doesn't own the item, as a handoff's recipient is today |
| Two repositories keep work items in one tracker | They share its part names, as step 1 says, so a part named in both is broken in both |
| The main branch is this clone's, not the hosting service's | A merge not yet fetched isn't seen until `git fetch`, and a local commit to it counts, as for parts and plugins today |
| A person's own start is refused | The check doesn't ask who starts the session. They give a go-ahead and start it again |
| Who reads these commands' output | People, agents and TJ's tests. A refusal is text on standard error and a failing exit, or the tool's error result, like their other refusals |

---

## 9. The tests

Integration tests in `tests/it` run the installed entry point against the fake `gh` and the fake Azure server they use today, with a temporary database.

| Done when | Passes when | Where |
| --- | --- | --- |
| 2. A broken part refuses | With #374 open, P1, broken and affecting `review`, and `needs = ["review"]`: `tj claude '#546'`, P2, exits non-zero naming #374 and `tj priority allow`, starts no client and records no owner. `tj codex '#546'` and `take_item` are refused the same way. So is `tj handoff '#546' --next …`, which opens no tab and records nothing, and `--to`. A broken P2 refuses P3 work, and #400's own fix is refused because of #374 | `launch.rs`, `mcp.rs`, `claude.rs`; unit tests for the rule |
| 2. Every way to own is checked | With the same fault, `create_item` with `owner` set to `self` files the item with no owner and says why. `watch_pull_request` registers no wait, and `tj sessions link` as owner links nothing | `owners.rs`, `waits.rs`, `sessions.rs` |
| 2. One work item, one session | With #546 owned by another session, `tj claude '#546'` and `take_item` are refused naming that session, and nothing is recorded. A session that owns #546, or was started with it, calls `take_item` for #551: refused naming #546. Once the pull request it waits for merges, its `take_item` for #551 goes through | `launch.rs`, `mcp.rs`, `owners.rs` |
| 3. Others are taken | With `docs` broken, a work item that needs only `ci` is taken. `tj claude '#374'` starts and its session owns #374. #700, a P3 sub-issue of #374, is taken though P2 #400 breaks `ci`; #700's own sub-issue is refused. P1 work is taken. A broken work item missing a field holds nothing back | `launch.rs`, `names.rs`; unit tests |
| 3. Nothing read | A session that owns #546 calls `take_item` for it, or is reopened with `tj recover`: no request is sent. `tj claude` with no ITEM, and a handoff that names no work item, send none. In a repository with no parts, `tj claude '#546'` starts and owns #546 without asking what is broken | `launch.rs`, `mcp.rs`, `claude.rs` |
| 4. A person allows one | With `go-ahead` on #546, the take goes through and the fake tracker no longer holds the mark. A take of #551 next is refused. When the mark can't be taken off, the take is refused. `tj priority allow '#546'` from a shell prints #374 and adds the mark, and adds nothing when nothing holds #546 back | A new `priority.rs`, `github.rs`, `azure.rs` |
| 4. An agent's attempt is refused | `tj priority allow '#546'` with `CLAUDECODE=1`, with `CODEX_THREAD_ID` set, or with a recorded open session's `tj` as a parent and the variables removed: refused, and no mark is added | `priority.rs`, `processes.rs` |
| 5. Closed or unmarked | With #374 closed, or its `broken` label gone, the take goes through. In a session, `tj item edit '#374'` with `--broken=false`, with `--priority P3`, or with an `--affects` that drops `review` is refused; from a shell each goes through. Adding `--broken` to another work item in a session isn't refused | `items.rs` |
| 8. Unreachable | With the fake `gh` failing the list, the take goes through, exits 0 and prints the "couldn't check" line. The same when it fails the read of the work item taken. With two trackers and one failing, the other's broken work item still refuses | `launch.rs`, `mcp.rs` |
| Both trackers | GitHub is asked for open issues labelled `broken`, a pull request so labelled is left out, a sub-issue's reply gives its parent, and `go-ahead` is added and removed. Azure Boards is asked for open work items tagged `broken`, `System.Parent` gives the parent, and the tag is added and removed | `github.rs`, `azure.rs` |

- **Unit tests beside the code:** each row of [the rule](#52-the-rule)'s tables, and which edits lift what holds work back.
- **Natively,** a new session of each client lists `take_item` among TJ's tools, at the versions `clients.toml` pins.

---

## 10. Running it

**Before it is used:** a repository that lists `parts` and `needs` on its main branch and selects a tracker, and a `gh` or Azure sign-in. In a repository that lists no parts, a take only records its owner.

1. **Merge the pull request that builds step 2,** from a session as usual. It changes no table, so no store starts again and no session has to close.
2. **New sessions have it.** `tj` updates itself before it starts or resumes a session, as [keep TJentic current](../../docs/sessions/README.md#keep-tjentic-current) says.
3. **A session already open** keeps the tools it started with, so it has no `take_item` until `tj recover` reopens it.
4. **What is held back at once in `tjentic/tjentic`.** On 24 Dec 2026, #641 (P1) says `review` is broken, and #658 (P2) and #689 (P3) say so too.
   - Every change here needs `review`, so only P1 work and #641's direct sub-issues can be taken until #641 closes or its mark comes off.
   - Before the merge, Tommy looks at `gh issue list --label broken` and takes off each mark he doesn't mean.

**Going back:** roll back to the earlier build as [keep TJentic current](../../docs/sessions/README.md#keep-tjentic-current) says. Nothing in TJ's database needs undoing. A `go-ahead` left on a work item means nothing to an earlier build: take it off in the tracker.

---

## 11. Delivery

This design is one pull request, for Tommy's acceptance. The code is one more, from `main`, built in this order once the design is accepted:

| Step | Ships | Acceptance cases | Needs | State |
| --- | --- | --- | --- | --- |
| 1 | Both trackers list the open work items marked broken, read a work item's parent, and add and remove the go-ahead | "Both trackers" | Nothing | Not started |
| 2 | The rule | Unit tests for [the rule](#52-the-rule) | Nothing | Not started |
| 3 | `tj claude ITEM`, `tj codex ITEM` and `take_item`, and the check in every way a session becomes an owner | Done when 2, 3 and 8 | Steps 1 and 2 | Not started |
| 4 | `tj priority allow` | Done when 4 | Steps 1 and 2 | Not started |
| 5 | The refusals in `tj item edit` from a session | Done when 5 | Step 4, for how TJ tells who is asking | Not started |
| 6 | The docs: [`docs/sessions`](../../docs/sessions/README.md), [`docs/items`](../../docs/items/README.md), [`docs/workflows`](../../docs/workflows/README.md) and [`docs/architecture`](../../docs/architecture/README.md); the plan's gaps, as built | The docs check | Steps 3 to 5 | Not started |

That pull request marks this page Built. Steps 3 to 5 of the [requirements](requirements.md) get designs of their own.

---

## 12. Rust design checklist

| Decision | Answer |
| --- | --- |
| Crates | The existing package `tj` |
| Modules | New `domain::item::take` holds the model of a take and its check: `Take`, `Hold`, `Cleared` and `Unchecked`. `domain::item::service` gains the use case, `Take::decide`. New `cli::priority` runs `tj priority allow` |
| Visibility | As the crate does: what the binary uses from the library is `pub`, and the rest is `pub(crate)` or private |
| Wiring | `cli::launch` reads ITEM as a `Reference`. It, `cli::handoff`, `cli::mcp`, `cli::items`, `cli::sessions` and the pull-request wait each read the main branch's parts, `needs` and trackers, build each adapter as `cli::items` does, and call `Take::decide` before they start a client, record an offer or make a session an owner. A launch carries its item in `Placement::item`, which exists. `cli::priority` and `cli::items` call `Invocation::in_session` before they lift a hold |
| Names | `Take` is one request for a session to take a work item. `Hold` is a broken work item that holds a take back. `Cleared` is a take the check let through. `Unchecked` is a tracker it couldn't read. None has a category word |
| Values | `Take` holds the work item's `Reference`, the repository's `Parts` and the `Needs` every change there has. `Hold` holds a broken work item's `Created`, `Priority` and title, and the parts it shares with the take, at least one. `Cleared` holds the `Unchecked` trackers and whether a go-ahead was used. `Unchecked` holds a tracker's name and why it couldn't be read. `Saved` gains the work item's parent, an `Option<Reference>`, and `Saved::has_go_ahead` reads the mark from the labels it already holds. `Mark::claims` leaves the go-ahead out, so an edit keeps it. No new value has a fallible constructor: `Hold`'s fields are private, and only `Take::holds` builds one |
| Entities | None new: a take is not kept |
| Aggregates | None new. A session owns its links, as today |
| State | None new. An owner is the `Role` a session's link already has |
| Behaviour | `Take::holds(&Found, &[Item])` is the rule: it returns each `Hold`, and finds a direct sub-issue's parent among the broken work items. `Take::decide`, in `item::service` as `Item::submit` is, reads through the ports, applies the rule and takes a go-ahead off when one lets the take through. Before it, `cli::launch` and `cli::mcp` read the owners the store records, as `tj item list` does, and refuse an item another session owns, or a second one, as `cli::handoff` refuses an owned item today. `Item::lifted_by(&Item)` says whether an edit lifts what a broken work item holds back. `Invocation::in_session` is a method of the invocation, which holds the caller: it compares `processes::Ancestor::all()` with the launches the store records as running. No free function |
| Events | None: nothing reacts to a take but the command that asked for it |
| Ports | `Tracker` gains `open_broken`, the open work items marked broken, each a `Saved`; `add_go_ahead`; and `remove_go_ahead`, which says whether the mark was there. Both adapters implement them, so none exists only to be mocked. No clock is read |
| Wire and row types | `github::issues` reads `parent_issue_url` and writes one label. `azure` reads `System.Parent`, gains the query for open work items tagged `broken`, and writes one tag. `project` gains reading every tracker the main branch lists. `cli::mcp` owns `take_item`'s arguments. No domain type derives serde |
| Storage | Diesel on SQLite, unchanged: no table, column or migration. The owner is the `session_links` row TJ writes today, through the operations that own those transactions today. A launch's item is `launches.reference`, and its `tj` process is `launches.wrapper_pid` with its start time |
| Error enums | `ports::BrokenError` for `open_broken`, and `ports::GoAheadError` for `add_go_ahead` and `remove_go_ahead`, which fail alike: each names the tracker and what failed, as `ports::ListError` does. `service::TakeError` for `Take::decide`: the work item doesn't exist, with the `ReadError::NotFound` as its source; broken work items hold it back, with each `Hold`; or its go-ahead couldn't be taken off, with the `GoAheadError`. A tracker TJ couldn't read, such as `ReadError::Denied` or `Unreachable`, is an `Unchecked` value, not an error. The commands report through `anyhow`, as they do today |
| Panics | None new |
| Crates compared | No general-purpose need is new, so no crate is added. Parent processes are read with `sysinfo`, as `processes::Ancestor` does today |
| Tests | [The tests](#9-the-tests). Unit tests sit in the file they test. Integration tests are modules of `tests/it`, against real SQLite in a temporary folder and the suite's fake `gh` and Azure server. No port is mocked |
| Toolchain | No change to the edition, the toolchain pin, the features or the checks. No `unsafe` |

---

## 13. Open questions

The six [decisions](#2-the-decisions) wait for Tommy. Two questions of his are open, and this design waits for neither:

- [ ] Where is an owner recorded, so that another machine sees it? This design keeps today's record, on this machine ([#642](https://github.com/tjentic/tjentic/issues/642)) (owner: Tommy)
- [ ] Does each work item get a new session, or may a session take the next once its first is done? [Decision 3](#2-the-decisions) allows the next, one at a time, as [vision §3](../../VISION.md#3-principles) asks (owner: Tommy)

---

## 14. Glossary

Affects, needs, priority, tracker and work item mean what the [requirements](requirements.md) and [`docs/items`](../../docs/items/README.md) say.

| Word | Meaning |
| --- | --- |
| Broken | A work item's mark that the parts it affects are broken now. A broken work item, on this page, is an open one with every field and that mark |
| Check | A rule TJ runs on a work item when a session takes it |
| Go-ahead | A person's permission for one take of one work item: the mark `go-ahead` on it, in its tracker |
| Holds back | A broken work item holds back a take of less important work that needs a part it affects: TJ refuses the take |
| Main branch | The repository's default branch, as this clone last fetched it |
| Owner | The one session a work item belongs to |
| Part | A named piece of a repository, listed in its `parts` |
| Session | One Claude or Codex conversation, opened with `tj claude` or `tj codex` |
| Take | A session takes a work item when it becomes its owner |

Not verified:

- Azure Boards' `System.Parent`, its query for a tag, and adding and removing a tag, against a live project or an Azure DevOps Server;
- that GitHub's issue list matches the `broken` label in any case, as its label names do;
- what GitHub answers when a label to remove is already gone;
- that an app such as T3 Code gives a session TJ's tools ([#545](https://github.com/tjentic/tjentic/issues/545)).

The code was read on 24 Dec 2026 at `14429e40`.

Sources, read 24 Dec 2026:

- **What was decided:** [the requirements](requirements.md); the [dropped design](https://github.com/tjentic/tjentic/blob/870764a6/designs/priority/design.md#5-decisions) with D1 to D16; [`VISION.md`](../../VISION.md); [`AGENTS.md`](../../AGENTS.md); the [plan](../../plans/migration/PLAN.md); `tjentic:concepts`, `tjentic:decisions` and `tjentic:ownership` in [tjentic/standards#5](https://github.com/tjentic/standards/pull/5).
- **How TJ works now:** [`docs/items`](../../docs/items/README.md), [`docs/workflows`](../../docs/workflows/README.md), [`docs/sessions`](../../docs/sessions/README.md) and [`docs/architecture`](../../docs/architecture/README.md).
- **Work items:** [#602](https://github.com/tjentic/tjentic/issues/602), [#612](https://github.com/tjentic/tjentic/issues/612), [#62](https://github.com/tjentic/tjentic/issues/62), [#641](https://github.com/tjentic/tjentic/issues/641), [#642](https://github.com/tjentic/tjentic/issues/642) and [#677](https://github.com/tjentic/tjentic/issues/677).
- **Code, under `src/`:** `cli.rs`, `cli/launch.rs`, `cli/handoff.rs`, `cli/mcp.rs`, `cli/sessions.rs`, `project.rs`, `project/parts.rs`, `processes.rs`, `sqlite/schema.rs`, `sqlite/sessions.rs` and `sqlite/handoffs.rs`.
- **Its domain, under `src/domain/`:** `item.rs` with its `assignment`, `handoff`, `ports` and `service`, `owner.rs`, `part.rs`, `priority.rs` and `session.rs`.
- **Outside:** GitHub's API for `tjentic/tjentic`'s issues labelled `broken`, its labels and #624, read with `gh`.
