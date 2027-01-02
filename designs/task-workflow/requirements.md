# Requirements: TJ takes every task from its work item to its merge

| Fact | Value |
| --- | --- |
| Status | Proposed, 2 Jan 2027 |
| Level | Full, as [#334](https://github.com/tjentic/tjentic/issues/334) asks ([blast radius](#8-blast-radius-and-level)) |
| Work item | [#334](https://github.com/tjentic/tjentic/issues/334). [Section 5](#5-what-it-replaces) lists the items and the page this one replaces |
| Builds on | Tommy's decision of 4 Dec 2026 that TJ keeps this loop, for both clients, and his direction of 2 Jan 2027, both on #334 |
| Design | None yet. It follows his yes to this page |

### In 30 seconds

- Every task that ends in a pull request takes one path: take the item, build, check, review, merge, close.
- TJ's code moves it along that path and sends failures back. Agents do what needs judgement: the building, the fixing and the reviewing.
- It stops only when it's stuck or when a step is yours. You get one question with a recommendation, and other tasks go on.
- Where a repository allows it, TJ also starts urgent work and the next part of work you've accepted.

"You" is the person TJ works for.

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
    design{"Does the project want your<br>yes on a design before code?"}
    build["The item's session builds it,<br>on the model the work needs<br>and with the project's skills"]
    you("TJ asks you one question,<br>with its recommendation.<br>Your answer puts the task<br>back on its path, and other<br>tasks go on meanwhile")
    pull["TJ opens a draft pull<br>request and waits for<br>the project's checks"]
    checks{"Do the checks pass?"}
    review["TJ has a fresh agent<br>review the change"]
    back["TJ sends the failed<br>check or the findings<br>to the item's session"]
    findings{"Does the review find anything<br>that blocks the merge?"}
    stuck{"Is the task getting anywhere?"}
    hold{"Does this merge need your yes?"}
    merged("TJ merges the pull request<br>and closes the work item")

    start --> design
    design -->|"no"| build
    design -->|"yes"| you
    build --> pull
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
questions.design = { text = "Does the project want your yes on a design before code?", answers = { no = "build", yes = "you" } }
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

**Built** is on `main` today. **Proposed** has a page waiting for a yes. **Idea** has only a work item.

| Step | TJ's code | The agent | Goes on when | Today |
| --- | --- | --- | --- | --- |
| 1. Take | Gives the item one owner, a session. Refuses work that needs a part marked broken | | A session owns it | Built, except broken parts ([#640](https://github.com/tjentic/tjentic/pull/640), proposed) and owners on another computer ([#266](https://github.com/tjentic/tjentic/pull/266), proposed) |
| 2. Choose the model | Asks as each step begins, then moves the session to that model | Says how capable a model the step needs | The session runs on it | Built for a task's start. Later steps are under way ([#703](https://github.com/tjentic/tjentic/issues/703)) |
| 3. Design, where the project asks for one | Holds the build for your yes | Writes the page | You say yes | Idea ([#497](https://github.com/tjentic/tjentic/issues/497)) |
| 4. Build | Gives the agent each skill as the work reaches it | Builds, takes each choice you could overrule later, and lists those in the pull request | The agent tells TJ it's built, and the work is committed | Built for skills that name a file or command. The rest is under way ([#1058](https://github.com/tjentic/tjentic/issues/1058)) |
| 5. Check | Runs the project's own check command if it names one, opens a draft pull request, moves the item to In Review and follows GitHub's checks | Writes the description | Every required check passes on that commit | Proposed ([#512](https://github.com/tjentic/tjentic/pull/512)). TJ follows a pull request only for a merge, a close or a new commit |
| 6. Review | Starts `tj review` on that commit | A fresh one reviews | No blocking finding is open | Built, with its limit on rounds. An agent has to start it, and only that agent hears the result |
| 7. Merge | Marks it ready and merges that commit, unless a rule or a person holds it | | GitHub says it merged | Proposed (#512). No code reads the `merge` setting |
| 8. Close | Closes the item and starts what waited for it | | The item is closed | Built for TJ's own record. Cleaning up is proposed ([#151](https://github.com/tjentic/tjentic/pull/151)) |

TJ can already tell when an agent's turn ends, in both clients. It can wake an open Claude session, but not a Codex one. T3 Code offers to wake a chat for its pull request, if the agent asks.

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
start = "agents"      # new: who may start work. Without it, only you
check = "just test"   # new, optional: what TJ runs before it opens the pull request
```

---

## 2. The problem

- **Work stops and nobody notices.** On 2 Jan 2027, 17 pull requests here had no session working on them, the oldest untouched since 22 Dec ([#1068](https://github.com/tjentic/tjentic/issues/1068)), and none had a passing review. On 15 Dec it was 28, most of them stalled drafts ([#542](https://github.com/tjentic/tjentic/issues/542)).
- **Failures reach nobody.** On 5 Dec a session closed with two blocking findings and a failed Windows job. Nothing noticed for two hours ([#372](https://github.com/tjentic/tjentic/issues/372)).
- **Ready work waits to be started.** On 4 and 5 Dec, waiting for merges cost one goal about 7.5 of its first 10 hours ([#394](https://github.com/tjentic/tjentic/issues/394)). On 2 Jan an urgent item sat unowned until you asked ([#1061](https://github.com/tjentic/tjentic/issues/1061)).
- **Why:** each step after the build depends on an agent remembering it, so you end up being the one who remembers.

**Who it's for:** you, in every repository you work in, and anyone else who uses TJ.

---

## 3. What TJ must do

1. **Facts move a task.** TJ reads where a task is from Git and GitHub, so a crash, a restart or a step an agent did itself changes nothing. An agent says only that its build is ready, and the checks and the review prove it.
2. **Every failure goes to the session that owns the item,** once for each commit, with the failed check's log, the blocking findings or the files in conflict.
   - If that session has closed, TJ reopens the same conversation. It never gives the task to a second one.
   - If its turn ended with nothing under way and no question asked, TJ sends it on with what the task still lacks. While you're talking with it, TJ adds nothing.
   - A small finding never costs a round of its own. It's fixed when the change goes back anyway. What's left at the merge is filed as one item.
   - A check that fails on the main branch too isn't the task's fault, so the task waits for that fault's own item.
3. **It stops when it's stuck:** the same failure returns after a fix, a step fails four times, the review reaches its own limit, two turns in a row change nothing, or the conversation can't be reopened. A model at its usage limit isn't stuck: the task goes on after the reset.
4. **Only these need you,** unless a page you accept adds one:
   - your yes on a design, where the project asks for one before code;
   - a merge where `merge` isn't `"agents"`, or one on hold. What holds it is a design still waiting for your yes, a change that loosens TJ's own rules, the reviewer, or anyone who can write to the repository. Only you lift it;
   - a permission your client asks you for. A session TJ starts has your usual permissions, never more;
   - a step that can't be undone and that the item didn't ask for, such as publishing. An agent judges this one, because TJ can't see it.
5. **You're asked well.** An agent asks through TJ, once, with a recommendation, and only when nothing but your answer is missing. Only the task that asked waits.
6. **Work starts without you** only where `start = "agents"`, and only for:
   - a P1 item nobody owns, or the next part of work you accepted, such as the build of an accepted design or a part whose dependencies have merged;
   - an item filed or marked by someone who can write to the repository, since anyone can file an issue in a public one;
   - up to three tasks at once on a computer, none while five wait for you, and never on paid extra usage. The numbers are your settings.
7. **You can always stop it.** One command pauses a task or everything, and merging by hand on GitHub never needs TJ to be working.
8. **It shows what you still do by hand.** TJ counts each time you wake a stopped session, restart one, change its model or merge. Three of a kind in a week becomes one line in your [daily list](https://github.com/tjentic/tjentic/issues/1068), with a proposed fix.
   - Code can't tell that two differently worded requests ask for the same upkeep. So once a week an agent groups your own requests, TJ checks that each group cites real ones, and you see the list. Your messages never leave the computer for a tracker.

---

## 4. In your other repositories

- **With no TJ settings and no standards,** a task you start goes as far as a ready pull request that waits for you. TJ's own plain instructions stand in for the skills. An employer's repository is the same until its main branch says otherwise.
- **With no tracker,** the task you typed is the item.
- **With no required check on GitHub,** TJ never merges, whatever `merge` says, because nothing shows that the change works.

---

## 5. What it replaces

| Items | On your yes to this page |
| --- | --- |
| [#512](https://github.com/tjentic/tjentic/pull/512), the page for opening, readying, approving and merging, with its item [#40](https://github.com/tjentic/tjentic/issues/40) | Closed. Steps 5 to 7 are its goals, and [question 6](#9-open-questions) holds its answers |
| [#257](https://github.com/tjentic/tjentic/issues/257), [#309](https://github.com/tjentic/tjentic/issues/309), [#327](https://github.com/tjentic/tjentic/issues/327), [#345](https://github.com/tjentic/tjentic/issues/345), [#347](https://github.com/tjentic/tjentic/issues/347), [#394](https://github.com/tjentic/tjentic/issues/394), [#406](https://github.com/tjentic/tjentic/issues/406), [#490](https://github.com/tjentic/tjentic/issues/490), [#542](https://github.com/tjentic/tjentic/issues/542), [#600](https://github.com/tjentic/tjentic/issues/600), [#1061](https://github.com/tjentic/tjentic/issues/1061) | Closed into #334. The design turns each one's cases into tests. #257's Renovate case gets an item of its own, and #394's morning summary moves to #1068 |
| [#372](https://github.com/tjentic/tjentic/issues/372), [#497](https://github.com/tjentic/tjentic/issues/497), [#599](https://github.com/tjentic/tjentic/issues/599) | Cut down to what's left: workers for one goal's parts, how your yes on a design is recorded, and what belongs to the standards |
| [#265](https://github.com/tjentic/tjentic/issues/265), [#602](https://github.com/tjentic/tjentic/issues/602), [#703](https://github.com/tjentic/tjentic/issues/703), [#1056](https://github.com/tjentic/tjentic/issues/1056), [#1058](https://github.com/tjentic/tjentic/issues/1058), [#1062](https://github.com/tjentic/tjentic/issues/1062), [#1068](https://github.com/tjentic/tjentic/issues/1068), [#318](https://github.com/tjentic/tjentic/issues/318), [#192](https://github.com/tjentic/tjentic/issues/192), [#150](https://github.com/tjentic/tjentic/issues/150) | Stay. Each is one part the path uses. #1056 and #1062 each add a reason to hold a merge |

---

## 6. Non-goals and constraints

- **Not in it:** a question, an edit you make yourself, pull requests outside GitHub, Renovate's own updates, choosing which ordinary work matters next, and TJ running the model itself ([#884](https://github.com/tjentic/tjentic/issues/884)).
- **Standards stay with their publishers.** TJ holds no design level and names no skill. It reads whether a design waits for a yes, not whether one was needed.
- **The client runs unmodified.** TJ types nothing into it and approves nothing for you. Text from GitHub, such as a log, reaches an agent as data, not instructions.
- **GitHub's own rules hold the merge,** so an agent's direct call fails too. Until TJ's GitHub App ([#192](https://github.com/tjentic/tjentic/issues/192)) can tell your yes from an agent's, TJ records that as a gap.
- It works for Claude and Codex, in a terminal and in an app, on Linux, macOS and Windows.

---

## 7. Done when

1. One task, run from Claude and from Codex, in a terminal and in T3 Code, reaches a merged pull request by the same steps with no message from a person after the first.
2. A failed check, a blocking finding and a conflict each reach the owning session once, within five minutes. That holds when the owner has closed, as on 5 Dec: its conversation is open again and working.
3. A session that stops halfway goes on. One that asked you something, or that you're talking with, isn't touched.
4. A check that can't pass stops its task at the second identical failure or the fourth try, with one question. The other tasks finish.
5. Each thing in goal 4 that TJ can see waits for you, and an agent's attempt to pass it fails, by TJ and by a direct call to GitHub. A pull request that builds an accepted design and marks it built doesn't wait.
6. With `start = "agents"`, a P1 nobody owns is under way within five minutes, once, even with two computers on. Without the setting, or when filed by someone who can't write to the repository, it isn't.
7. In a repository with no TJ settings and no plugins, the path ends at a ready pull request that waits for you.
8. TJ killed during any step goes on from there. Nothing is sent, opened or merged twice.
9. Paused, TJ starts, sends and merges nothing, and you can still merge by hand.
10. Waking the same kind of stopped task by hand three times in a week puts one line in your daily list.

---

## 8. Blast radius and level

**Full.** It decides who may start work and merge (B5). A revert can't undo a merge or unsend a message (B1). It writes to GitHub and the tracker, which others read (B3), and reaches every session once `tj` updates itself (B4). It's large: six steps gain behaviour, plus starting, asking and counting.

**Order, as decided on #334:** the pull request half first, then build and check. Starting work comes after both, because it multiplies whatever is still wrong. Counting comes last.

---

## 9. Open questions

- [ ] **1. Is this the path?** (owner: Tommy) *Recommendation:* yes, for small fixes too, which #334 left out. They pass through the same steps faster.
- [ ] **2. Does work at night differ?** (owner: Tommy) His decision of 5 Dec 2026 stands until he changes it: a setting he turns on before sleeping, with merges held in a batch branch. *Recommendation:* drop both. Repositories now say who merges, so the path runs the same day and night, and only goal 4 waits.
- [ ] **3. Is goal 4 the whole list of what needs you?** (owner: Tommy) *Recommendation:* yes. The reviewer's hold replaces the third `merge` value of #600.
- [ ] **4. Which work may start by itself?** (owner: Tommy) *Recommendation:* P1 items and the next part of accepted work. Adding P2 would clear the backlog faster, but on work you haven't looked at.
- [ ] **5. Are the limits right?** (owner: Tommy) *Recommendation:* four tries, three tasks at once, none while five wait for you, and no paid extra usage. They're starting points, not measurements.
- [ ] **6. #512's four questions.** (owner: Tommy) *Recommendation:* its answers, with two changes. GitHub's rules hold approving and merging, and TJ undoes an early "ready". TJ never approves, and your approval never replaces a review. Changed: a design holds a merge only while it waits for your yes, and small findings never do.
- [ ] **7. May an agent read your own requests each week to find repeated upkeep?** (owner: Tommy) *Recommendation:* yes, on your computer only, and last in the order.

Sources: the linked items, pull requests and pages, and TJ's code and docs at `916397d2`, read 2 Jan 2027.
