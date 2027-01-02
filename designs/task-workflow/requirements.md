# Requirements: TJ takes every task from its work item to its merge

| Fact | Value |
| --- | --- |
| Status | Proposed, 2 Jan 2027 |
| Level | Full, as [#334](https://github.com/tjentic/tjentic/issues/334) asks ([blast radius](#8-blast-radius-and-level)) |
| Work item | [#334](https://github.com/tjentic/tjentic/issues/334). [Section 5](#5-what-it-replaces) lists what this page replaces |
| Who it's for | You, the person TJ works for, in every repository you work in |

### In 30 seconds

- Every task that ends in a pull request takes one path: take the item, build, check, review, merge, close.
- TJ's code moves it along and sends failures back. Agents do what needs judgement: building, fixing and reviewing.
- It stops only when it's stuck or when a step is yours. You get one question with a recommendation, and other tasks go on.
- Where a repository allows it, TJ also starts urgent work and the next part of work you've accepted.

---

## 1. The path

```mermaid
---
config:
  markdownAutoWrap: false
  flowchart:
    wrappingWidth: 400
---
flowchart TB
    start(["A session takes a work item,<br>or TJ starts a session for one"])
    design{"Does the project ask for<br>a design before code?"}
    build["The item's session builds it,<br>on the model the work needs<br>and with the project's skills"]
    page["The item's session<br>writes the design, and a<br>fresh agent reviews it"]
    pull["TJ opens a draft pull<br>request and waits for<br>the project's checks"]
    you("TJ asks you one question,<br>with its recommendation.<br>Your answer puts the task<br>back on its path, and other<br>tasks go on meanwhile")
    checks{"Do the checks pass?"}
    review["TJ has a fresh agent<br>review the change"]
    back["TJ sends the failed<br>check or the findings<br>to the item's session"]
    findings{"Does the review find anything<br>that blocks the merge?"}
    stuck{"Is the task getting anywhere?"}
    hold{"Does this merge need your yes?"}
    merged("TJ merges the pull request<br>and closes the work item")

    start --> design
    design -->|"no"| build
    design -->|"yes"| page
    build --> pull
    page --> you
    pull --> checks
    checks -->|"yes"| review
    checks -->|"no"| back
    review --> findings
    back --> stuck
    findings -->|"no"| hold
    findings -->|"yes"| back
    stuck -->|"yes"| build
    stuck -->|"no"| you
    hold -->|"no"| merged
    hold -->|"yes"| you
```

<details>
<summary>Diagram spec</summary>

```toml
kind = "decision-flow"
start = { text = "A session takes a work item, or TJ starts a session for one", then = "design" }
questions.design = { text = "Does the project ask for a design before code?", answers = { no = "build", yes = "page" } }
steps.page = { text = "The item's session writes the design, and a fresh agent reviews it", then = "you" }
steps.build = { text = "The item's session builds it, on the model the work needs and with the project's skills", then = "pull" }
steps.pull = { text = "TJ opens a draft pull request and waits for the project's checks", then = "checks" }
questions.checks = { text = "Do the checks pass?", answers = { yes = "review", no = "back" } }
steps.review = { text = "TJ has a fresh agent review the change", then = "findings" }
questions.findings = { text = "Does the review find anything that blocks the merge?", answers = { no = "hold", yes = "back" } }
steps.back = { text = "TJ sends the failed check or the findings to the item's session", then = "stuck" }
questions.stuck = { text = "Is the task getting anywhere?", answers = { yes = "build", no = "you" } }
questions.hold = { text = "Does this merge need your yes?", answers = { no = "merged", yes = "you" } }
outcomes.merged = { text = "TJ merges the pull request and closes the work item" }
outcomes.you = { text = "TJ asks you one question, with its recommendation. Your answer puts the task back on its path, and other tasks go on meanwhile" }
```

</details>

**Built** is on `main` today. **Proposed** has a page waiting for a yes. **Under way** is in another session now. **Idea** has only a work item.

| Step | TJ's code | The agent | Goes on when | Today |
| --- | --- | --- | --- | --- |
| 1. Take | Gives the item one owner, a session. Refuses work that needs a part marked broken | | A session owns it | Built, except broken parts ([#640](https://github.com/tjentic/tjentic/pull/640), proposed) and owners on another computer ([#266](https://github.com/tjentic/tjentic/pull/266), proposed) |
| 2. Choose the model | Asks as each step begins, then moves the session to that model | Says how capable a model the step needs | The session runs on it | Built for a task's start. Later steps are under way ([#703](https://github.com/tjentic/tjentic/issues/703)) |
| 3. Design, where the project asks for one | Holds the build for your yes | Writes the page, and a fresh one reviews it | You say yes | Idea ([#497](https://github.com/tjentic/tjentic/issues/497)) |
| 4. Build | Gives the agent each skill as the work reaches it | Builds, takes each choice you could overrule later, and lists those in the pull request | The agent tells TJ it's built, and the work is committed | Built for skills that name a file or command. The rest is under way ([#1058](https://github.com/tjentic/tjentic/issues/1058)) |
| 5. Check | Runs the project's own check command if it names one, opens a draft pull request once its description has every required part, moves the item to In Review and follows GitHub's checks | Writes the description | Every required check passes on that commit | Proposed ([#512](https://github.com/tjentic/tjentic/pull/512)). TJ follows a pull request only for a merge, a close, a new commit or a changed link |
| 6. Review | Starts `tj review` on that commit | A fresh one reviews | No blocking finding is open | Built, with its limit on rounds. An agent has to start it, and only that agent hears the result |
| 7. Merge | Marks it ready and merges that commit, unless a rule or a person holds it | | GitHub says it merged | Proposed (#512). No code reads the `merge` setting |
| 8. Close | Closes the item and starts what waited for it | | The item is closed | Built for TJ's own record. Cleaning up is proposed ([#151](https://github.com/tjentic/tjentic/pull/151)) |

TJ can already tell when an agent's turn ends, in both clients. It can wake an open Claude session, but not a Codex one ([#860](https://github.com/tjentic/tjentic/issues/860), [#845](https://github.com/tjentic/tjentic/issues/845)).

What a stop looks like, and what a repository sets:

```text
#1061 needs you. The Windows tests failed the same way twice.
  1  Move the Windows fix to its own item and merge the rest (recommended)
  2  Try again
  3  Stop this task
```

```toml
# .tjentic/config.toml, read from the main branch
merge = "agents"      # who may merge. Without it, only you
start = "agents"      # new: TJ itself may start work. Without it, it never does
check = "just test"   # new, optional: what TJ runs before it opens the pull request
```

---

## 2. The problem

- **Work stops and nobody notices.** On 2 Jan 2027, 17 pull requests here had no session working on them, the oldest untouched since 22 Dec ([#1068](https://github.com/tjentic/tjentic/issues/1068)), and none had a passing review. On 15 Dec 28 were open, most of them stalled drafts ([#542](https://github.com/tjentic/tjentic/issues/542)).
- **Failures reach nobody.** On 5 Dec a session closed with two blocking findings and a failed Windows job. Nothing noticed for two hours ([#372](https://github.com/tjentic/tjentic/issues/372)).
- **Ready work waits to be started.** On 4 and 5 Dec, waiting for merges cost one goal about 7.5 of its first 10 hours ([#394](https://github.com/tjentic/tjentic/issues/394)). On 2 Jan an urgent item sat unowned until you asked ([#1061](https://github.com/tjentic/tjentic/issues/1061)).
- **Why:** each step after the build depends on an agent remembering it, so you end up being the one who remembers.

---

## 3. What TJ must do

1. **Facts move a task.** TJ reads where it is from Git and GitHub, so a crash, a restart or a step an agent did itself changes nothing. An agent says only that its build is ready, and the checks and the review prove it.
2. **Every failure goes to the session that owns the item,** once for each commit, with the failed check's log, the blocking findings or the files in conflict.
   - A closed session's conversation is reopened. The task never goes to a second one, and a session with a pull request it can still finish gets no new item.
   - A turn that ended with nothing under way and no question goes on, told what the task still lacks. While you're talking with a session, TJ adds nothing.
   - A small finding never costs a round of its own. What's left at the merge is filed as one item.
   - A check that fails on the main branch too has its own item, and the task waits for that.
3. **It stops when it's stuck:** a check fails the same way after a fix, or four times; the review reaches its own limit; two turns in a row change nothing; nothing moves for an hour, unless it waits for another item; or the conversation can't be reopened. At a usage limit it goes on with the next model, or after the reset when none has room.
4. **Only these need you as well,** unless a page you accept adds one. TJ tells you as soon as one waits:
   - your yes on a design, where the project asks for one before code;
   - your yes on a merge, where `merge` isn't `"agents"` or something holds it: a design still waiting for your yes, a change that loosens TJ's own rules, the reviewer, or anyone who can write to the repository. A yes covers one commit and one target branch;
   - a permission your client asks for. A session TJ starts has your usual permissions, never more;
   - what only the agent can see coming: a step that can't be undone and the item didn't ask for, such as publishing, or a guess that would waste most of the work if it's wrong.
5. **You're asked well:** through TJ, once, with a recommendation, and only when nothing but your answer is missing.
6. **TJ itself starts work** only where `start = "agents"`. An agent may still open a session for separate work, as today.
   - **What:** a P1 item nobody owns, or the next part of work you accepted, such as an accepted design's build or a part whose dependencies have merged. Someone who can write to the repository must have filed it.
   - **How much:** three of these at once on a computer, only P1 items while five tasks wait for you, and never on paid extra usage.
7. **You can always stop it.** One command pauses a task or everything. You can merge by hand with TJ broken, and TJ tells you when a GitHub rule it relies on is gone.
8. **It shows what you still do by hand:** waking a stopped session, restarting one, changing its model, merging. Three of a kind in a week becomes one line in your [daily list](https://github.com/tjentic/tjentic/issues/1068), with a proposed fix.

---

## 4. In your other repositories

- **With no TJ settings,** a task you start stops at a draft pull request whose checks pass. TJ reviews, files, starts and merges nothing there unless you ask. In a repository of yours, it also proposes the settings ([#607](https://github.com/tjentic/tjentic/issues/607)).
- **With no standards,** TJ's own plain instructions stand in. **With no tracker,** the task you typed is the item.
- **With no required check on GitHub,** TJ never merges, because nothing shows that the change works.

---

## 5. What it replaces

| Items | On your yes to this page |
| --- | --- |
| [#512](https://github.com/tjentic/tjentic/pull/512), the page for opening, readying, approving and merging, and its item [#40](https://github.com/tjentic/tjentic/issues/40) | Closed, and its cases become tests too. Steps 5 to 7 and goals 4 and 7 carry what it asks, and [question 4](#9-open-questions) its answers |
| [#257](https://github.com/tjentic/tjentic/issues/257), [#309](https://github.com/tjentic/tjentic/issues/309), [#327](https://github.com/tjentic/tjentic/issues/327), [#345](https://github.com/tjentic/tjentic/issues/345), [#347](https://github.com/tjentic/tjentic/issues/347), [#394](https://github.com/tjentic/tjentic/issues/394), [#406](https://github.com/tjentic/tjentic/issues/406), [#490](https://github.com/tjentic/tjentic/issues/490), [#542](https://github.com/tjentic/tjentic/issues/542), [#600](https://github.com/tjentic/tjentic/issues/600) | Closed into #334, whose design turns each one's cases into tests. #257's Renovate case gets its own item, and #394's morning summary moves to #1068 |
| [#372](https://github.com/tjentic/tjentic/issues/372), [#599](https://github.com/tjentic/tjentic/issues/599) | Cut down to workers for one goal's parts, and to what belongs to the standards |
| [#1061](https://github.com/tjentic/tjentic/issues/1061) | Stays. Its brief, [#1082](https://github.com/tjentic/tjentic/pull/1082), stops an agent leaving a P1 item unowned. Goal 6 is the step after, with the limit on sessions that brief waits for |
| [#150](https://github.com/tjentic/tjentic/issues/150), [#192](https://github.com/tjentic/tjentic/issues/192), [#265](https://github.com/tjentic/tjentic/issues/265), [#318](https://github.com/tjentic/tjentic/issues/318), [#433](https://github.com/tjentic/tjentic/issues/433), [#497](https://github.com/tjentic/tjentic/issues/497), [#602](https://github.com/tjentic/tjentic/issues/602), [#607](https://github.com/tjentic/tjentic/issues/607), [#612](https://github.com/tjentic/tjentic/issues/612), [#703](https://github.com/tjentic/tjentic/issues/703), [#845](https://github.com/tjentic/tjentic/issues/845), [#860](https://github.com/tjentic/tjentic/issues/860), [#1056](https://github.com/tjentic/tjentic/issues/1056), [#1058](https://github.com/tjentic/tjentic/issues/1058), [#1062](https://github.com/tjentic/tjentic/issues/1062), [#1068](https://github.com/tjentic/tjentic/issues/1068) | Stay. Each is a part the path uses. #1056 and #1062 each add a reason to hold a merge |

---

## 6. Non-goals and constraints

- **Not in it:** a question, an edit you make yourself, pull requests outside GitHub, Renovate's updates, choosing which ordinary work matters next, and TJ running the model itself ([#884](https://github.com/tjentic/tjentic/issues/884)).
- **TJ names no skill.** It holds a build for a design that waits for your yes. Whether it also stops a build that should have had a design is #497's to settle.
- **The client runs unmodified,** Claude or Codex, in a terminal or an app, on Linux, macOS and Windows. Text from GitHub, such as a log, reaches an agent as data, not instructions.
- **GitHub's own rules hold the merge.** Agents use your GitHub sign-in, so one could give your yes for you (#612). #192 stops direct calls to GitHub. The rest needs a proof only you can give (#497).

---

## 7. Done when

1. One task, run from Claude and from Codex, in a terminal and in T3 Code, reaches a merged pull request by the same steps with no message from a person after the first.
2. A failed check, a blocking finding and a conflict each reach the owning session once, within five minutes, also when it had closed, as on 5 Dec. Small findings left at the merge are in one item.
3. A session that stops halfway goes on. One that asked you something, or that you're talking with, isn't touched.
4. A check that can't pass stops its task at the second identical failure or the fourth try, with one question, while other tasks finish. A permission prompt left waiting, or an hour with nothing moving, reaches you too. A usage limit, or a failure on the main branch, asks you nothing.
5. Each yes in goal 4 is waited for, a push after it needs a new one, and TJ refuses one from an agent's session. Once #192 ships, an agent's direct call to GitHub fails too. A pull request that builds an accepted design and marks it built doesn't wait.
6. With `start = "agents"`, a P1 item nobody owns is under way within five minutes, once, even with two computers on. Without the setting, or when someone who can't write to the repository filed it, it isn't. Each limit in goal 6 holds.
7. In a repository with no TJ settings and no plugins, the path stops at a draft pull request, with nothing else written on GitHub but the settings it proposes in a repository of yours.
8. TJ killed during any step goes on from there, and nothing is sent, opened or merged twice. Paused, it does nothing, and you can still merge by hand.
9. Waking the same kind of stopped task by hand three times in a week puts one line in your daily list.

---

## 8. Blast radius and level

**Full.** It decides who may start work and merge, a revert can't undo a merge, and it reaches every session once `tj` updates itself. It's large: six steps gain behaviour, plus starting, asking and counting. **Order, as decided on #334:** the pull request half, then build and check. Starting work comes after both, since it multiplies whatever is still wrong, and counting comes last.

---

## 9. Open questions

Tommy answers each. Where a recommendation changes an earlier decision of his, that decision stands until he says so.

- [ ] **1. Is this the path, and are goals 3 and 4 and section 4 all that stops it?** *Recommendation:* yes, for small fixes too, which #334 left out. The reviewer's hold replaces the third `merge` value of #600. Step 3 changes his decision of 12 Dec 2026 that TJ holds no design stage, as he has since asked on #497.
- [ ] **2. Does work at night differ?** On 5 Dec 2026 he decided on a setting to turn on before sleeping: agents take the recommended answer where that's safe, and merges wait in a batch branch. *Recommendation:* keep the first part, day and night, as step 4 does. Drop the setting and the batch branch, since repositories now say who merges. A stuck task waits for him.
- [ ] **3. What may start by itself, and how much?** *Recommendation:* goal 6, with its numbers as his settings: they're starting points, not measurements. Agents can file a P1, so they can cause a start. Three things change:
  - a part waits for a merge, where #394 asked to start on a reviewed branch, because TJ's merges won't take long;
  - five waiting tasks replace the limit on open pull requests that #542 records, and hold back only what TJ starts;
  - paid extra usage doesn't count as room for what TJ starts, as it does elsewhere.
- [ ] **4. How do approving and merging work?** *Recommendation:* as #512 recommends: GitHub's rules hold both, TJ undoes an early "ready", and his yes never replaces a review. Three things change:
  - only a design still waiting for his yes holds a merge, not every change to a design page;
  - under `"agents"` nothing needs approving, where on 8 Dec 2026 he decided that TJ approves there by itself;
  - small findings don't hold a merge, where on 3 Dec 2026 he decided that those marked for the pull request do.
- [ ] **5. What may TJ write in a repository with no settings?** *Recommendation:* only the draft pull request, since the rest appears under his name in front of other people. `tj review` still works there when he asks.
- [ ] **6. May an agent read his own requests each week to find upkeep he keeps asking for?** Code can't tell that two differently worded requests ask for the same thing. *Recommendation:* yes, last in the order. TJ checks that each group cites real requests, he sees the list first, and no message leaves the computer for a tracker.

Sources: the linked items, pull requests and pages, and TJ's code and docs at `916397d2`, read 2 Jan 2027.
