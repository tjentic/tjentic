# No file merges that its skills never reached: design

| Fact | Value |
| --- | --- |
| Status | Accepted 2 Jan 2027 |
| Level | Full: it changes what the review gate lets merge |
| Requirements | [The requirements](requirements.md) |
| Item | [#1056](https://github.com/tjentic/tjentic/issues/1056) |
| Builds on | [The review gate](../review-gate/design.md) and the gate before a step ([#815](https://github.com/tjentic/tjentic/pull/815)) |
| Scope | `tj` only: its hook, how it reads a command, a new gate and `tj review` |

### In 30 seconds

- An agent **ships** a file when it runs `git push` or `tj review` on a branch that changes it. TJ's hook treats both as steps, and asks about each file whose content has no record yet.
- An agent **answers for** a file it has written or committed since that file was last recorded. Before it ships, it gets the text of each skill it lacks, and is told to check each file it doesn't answer for. The step is stopped once for that, or once for each 100 files to check.
- When the step goes ahead, the hook records, for each file the agent answers for, the skills that agent has.
- `tj review` looks up the record of each file the pull request changes. One that is missing, or shows no agent with every skill that applies, stops the review before any status, so GitHub refuses the merge.
- It is a new gate that ships at `warn`. A repository turns it to `refuse`, and a pull request that only changes that setting is never held to it.

---

## 1. How a file gets its record

```mermaid
sequenceDiagram
    participant A as An agent, in a session TJ started
    participant H as TJ's hook, inside the client
    participant R as The records, in TJ's state folder
    participant V as tj review
    participant G as GitHub
    A->>H: Is about to run git push, on a branch that changes src/report.rs
    H-->>A: Stops the push once and gives rust:naming, which covers the file and the agent hasn't had
    A->>H: Checks the file against it and pushes again
    H->>R: Records that an agent holding rust:naming shipped this content of src/report.rs
    A->>V: Runs tj review 12, which the hook records again first, in case a commit followed the push
    V->>G: Fetches pull request 12's head and lists each file it changes, with its content
    V->>R: Looks up the record of each file's content
    V->>G: Each record shows an agent with every skill that applies, so the review runs and sets the status
    Note over V,G: With a record missing or short of a skill, tj review stops before any status
```

### 1.1 Key code

```text
src/
├── shell.rs                           # changed: Reading::ships, each folder a command runs `git push` or `tj review` in
├── worktree.rs                        # changed: a branch's files and a pull request's, each with the ID of its content
├── github/pull.rs                     # changed: whether a pull request merges into the default branch
├── domain/standards/content.rs        # new: Content, one file as a commit holds it
├── gates.rs                           # changed: the new gate's table, and Settings::read_at, the gates a commit sets
├── gates/skills/unchecked.rs          # new: the rule, which whatever sees an agent's calls can ask
├── gates/skills/unchecked/shipping.rs # new: what an agent lacks before it ships
├── gates/skills/unchecked/merging.rs  # new: the mode and the skills a pull request is held to
├── gates/skills/unchecked/records.rs  # new: Records, what agents held when they shipped each content
├── agents/hook.rs                     # changed: the shipping step, the files an agent answers for, and the launch's always-on skills
├── agents/claude.rs, agents/codex/    # changed: a session with any skill gets the hook, on both events after a compaction
└── cli/review.rs                      # changed: asks the gate once the change is listed, before any status
```

```toml
# .tjentic/config.toml. "warn" is the default.
[gates.skills.unchecked]
# A pull request isn't reviewed while a file it changes was checked against its skills by no agent.
mode = "refuse"
```

```rust
// domain/standards/content.rs
/// What a change leaves of one file: the change to it, and Git's ID of the bytes it has after.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Content { written: Written, blob: Oid }

// shell.rs
pub struct Reading {
    // …
    /// Each folder it runs `git push` or `tj review` in, placed as a commit's folder is.
    pub ships: Vec<PathBuf>,
}

// worktree.rs: both read `git diff --raw --no-abbrev -z --no-renames <base> <head>`.
impl Worktree {
    /// What the checked-out branch adds to the default branch as the remote last had it. A local
    /// default branch never stands for the remote's. What a file gained is told where `asks` its path.
    pub(crate) fn ahead(&self, asks: impl Fn(&str) -> bool) -> Result<Ahead, AheadError> { … }
}
/// The two commits compared, every path that differs, and each file added or changed, as HEAD holds it.
pub(crate) struct Ahead { range: Option<(Oid, Oid)>, paths: Vec<String>, contents: Vec<Content> }
impl Detached {
    /// Each file `candidate` adds or changes, as its head holds it, but for content the base
    /// branch's `tip` already holds there.
    pub fn contents(&self, candidate: &Candidate, tip: &Oid, asks: impl Fn(&str) -> bool)
        -> Result<Vec<Content>, ContentsError> { … }
}

// gates/skills/unchecked/records.rs
/// Each time an agent shipped a content, the skills it held: a file for each content under
/// `skills-checked/` in TJ's state folder, with one shipment's skill names on each line.
pub struct Records { folder: PathBuf }

impl Records {
    pub fn of(state: &Path) -> Self { … }
    /// Record one shipment: an agent holding `skills` shipped each of `contents`.
    pub fn add(&self, contents: &[Content], skills: &BTreeSet<String>) -> Result<(), RecordError> { … }
    /// What each agent that shipped `content` held, a set for each shipment; none where nothing is recorded.
    pub fn shipments(&self, content: &Content) -> Result<Vec<BTreeSet<String>>, RecordError> { … }
}

// gates/skills/unchecked.rs
/// The skills of a session or a review: those that apply to every file, and those that cover some.
pub struct Applied<'a> { pub always_on: &'a BTreeSet<String>, pub selected: &'a Selected }

/// What one file lacks.
pub enum Lack {
    /// Nothing records that an agent shipped it as it is.
    Unrecorded,
    /// Its record can't be read.
    Unreadable(RecordError),
    /// No one agent that shipped it held all its skills. The closest had none of these.
    Short(BTreeSet<String>),
}

/// The files of a change that no agent holding their skills wrote or checked.
pub struct Unchecked<'a>(Vec<(&'a Content, Lack)>);

impl<'a> Unchecked<'a> {
    /// Those of `change`, where `shipments` gives a content's record; `None` when there are none.
    pub fn find(
        applied: Applied<'_>,
        change: &'a [Content],
        shipments: impl Fn(&Content) -> Result<Vec<BTreeSet<String>>, RecordError>,
    ) -> Option<Self> { … }
    /// Hold the pull request whose head is `head` to the gate at `mode`.
    pub fn hold(self, mode: Mode, head: &Oid) -> Result<Option<Warning<'a>>, Refusal<'a>> { … }
}

/// Whether the change from `base` to `head` that touches `paths` only sets this gate, not counting
/// a table either side leaves empty.
pub fn only_sets_itself(repository: &Worktree, paths: &[String], base: &Oid, head: &Oid) -> bool { … }

// gates/skills/unchecked/shipping.rs
/// The skills an agent hasn't had that cover what it ships, and the files it doesn't answer for.
pub struct Unready<'a> { unread: Option<Unread<'a>>, files: Vec<(&'a Content, BTreeSet<String>)> }

// gates/skills/unchecked/merging.rs
/// The mode the base branch sets, or the stricter of that and `main`'s, and what can't be read of it.
pub fn mode(repository: &Worktree, tip: &Oid, main: Option<&Worktree>) -> (Mode, Vec<ReadError>) { … }

// agents/hook.rs
pub struct Launch {
    // …
    /// The names of the always-on skills the session started with. None in a file written before this.
    pub always_on: BTreeSet<String>,
}
```

```text
$ tj review 12 --lane L4 --reason "a small fix"
tj: pull request https://github.com/acme/shop/pull/12 can't be reviewed yet: no agent holding their skills wrote or checked these files as they are now
- src/report.rs: nothing records this content
- docs/report/README.md: shipped without documentation:topic-page
In a session TJ started in this repository, fetch, check out 3f2a9c1 and run tj review there: TJ first gives that agent each skill it lacks and names the files to check. If that session is refused again, run tj restart to take the base branch's pins, and tj report if its hook keeps failing.
```

### 1.2 Decisions

| Decision | Status | Why | What it affects |
| --- | --- | --- | --- |
| `tj review` refuses, before any status, a pull request with a file whose record is missing or short | Decided | `review` is the one check every merge already needs, and no status means no merge | What may merge |
| It is a new gate, `[gates.skills.unchecked]`, that ships at `warn`. This repository turns it to `refuse` in a later pull request, once its warnings have been right on real pull requests | Decided | A new rule gets its own table, and nothing is refused before it has been seen to work | When anything is refused |
| `git push` and `tj review` are steps the hook asks about, for content with no record yet | Decided | The agent gets what it lacks before it ships, whatever a compaction dropped | An agent can be stopped once at a push or a review |
| An agent is also stopped once for files it doesn't answer for, and told to check them | Decided | Otherwise an agent that has the skills would pass a file nobody read against them | Shipping another session's or a person's work |
| Every changed file a skill applies to needs a record, and an always-on skill applies to every file | Decided | A record that names the session's always-on skills is what shows the session had the standards | A pull request made outside a TJ session, such as a Renovate dependency update or an edit on GitHub, needs a TJ session to check it out once |
| A record is keyed by the file's path and content. It names skills whose text the agent was given or opened, at any version | Decided | Merging `main` leaves it valid and a later edit doesn't. Pins move every few hours, and the review applies the current text | What counts as held |
| The way out of a fault is to turn the gate down: a pull request into the default branch that changes only the gate's setting is never held, by the hook or by the review, and its review comment says so. TJ's own misreadings never refuse. The last resort is the ruleset, by a person | Decided | An agent can already turn a gate down by pull request, so this adds no power, and it can be tested | What happens when the check is wrong |
| A refusal writes nothing on GitHub | Decided | It needs no reviewer, and the caller is the one who can clear it | The pull request shows only a missing `review` |

---

## 2. Worked example

1. **An agent edits `src/report.rs` in a session TJ started.**
   - The gate before a step gives it `rust:naming` first, as today. The hook notes that this agent answers for the file.
2. **The conversation compacts, and the agent commits.**
   - The commit counts every changed file, so the agent gets `rust:naming` again before it.
3. **The agent runs `git push`.**
   - The hook lists what the branch changes against the default branch: `src/report.rs`, content `91362b5`, which has no record.
   - The agent has every skill that applies and answers for the file, so the push goes ahead. The hook records the shipment, `91362b5` with the agent's skills, and the agent no longer answers for the file.
4. **The agent runs `tj review 12 --lane L4 --reason "a small fix"`.**
   - The hook finds the record already there and asks nothing. `tj review` fetches the head, finds `src/report.rs` at `91362b5`, and the review runs.
5. **GitHub's "Update branch" merges `main` in.**
   - The file's content is the same, so its record still answers, and the next `tj review` passes from any folder.
6. **A session without TJ's hook pushes a fix to the same file.**
   - Nothing recorded the new content, so `tj review` refuses, naming the file.
7. **The first agent pulls that head and runs `tj review` again.**
   - The hook stops it once: it has the skills, but it hasn't written the file since its own shipment, so it is told to check `src/report.rs` against them.
   - It checks, runs the same command again, the hook records the shipment, and the review runs.

---

## 3. The boundary

| Inside | Outside | Talks to |
| --- | --- | --- |
| Reading `git push` and `tj review` as shipping steps | Skills that cover only a command or a moment ([#1058](https://github.com/tjentic/tjentic/issues/1058)) | Git, for the branch's and the pull request's files |
| The records, and the hook writing them | Whether an agent followed a skill, which the review judges | TJ's state folder |
| The new gate, at the hook and in `tj review` | A GitHub App of TJ's own, which would stop forgery and could hold a change to a gate to its owner's yes ([#192](https://github.com/tjentic/tjentic/issues/192)) | The plugins the review holds at the base branch's pins |
| The docs of both, in `docs/project-standards/README.md` | Rulesets, which don't change | |

---

## 4. The plan

### 4.1 What the hook keeps for each agent

Beside the launch's file, as the record of what an agent has had is kept today, one of each for every agent, subagents included:

| Kept | Holds | Cleared |
| --- | --- | --- |
| What it has had | Skills whose text TJ gave it, or that it opened | At a compaction, on either event a client runs after one |
| What it was only named | Skills a warning named, so it isn't told twice. Today these count as had | At a compaction |
| The files it answers for | Each file it wrote or committed in a call that went ahead, or was told to check | A file leaves when its shipment is recorded, so someone else's later change to it is asked about |

- **The launch's file** also names the session's always-on skills.
- **A session with any skill,** always-on or not, gets the hook, on both events a client runs after a compaction, since a record needs it. Today one whose skills cover nothing gets none.
- **A subagent's own compaction** clears nothing: no client is known to tell the hook of one. Its files still reach a merge through an agent that commits or ships them.

### 4.2 The shipping step

- **What counts.** `git push`, placed as `git commit` is today, so `-C`, `--git-dir` and `--work-tree` name its checkout. And `tj review`, in the folder it runs in, whatever folder its program is in. Nothing else: `gh pr create` and `gh pr merge` change no content.
- **Its own setting first.** Where the branch's whole change is the gate's own table, as [the check](#44-the-check-in-tj-review) tells it, the step asks nothing. A hook that wrongly stops every shipping step still lets the gate be turned down.
- **What it lists.** Every file that differs between the checkout's last commit and its merge base with the default branch as the remote last had it. A commit made on a local `main` is listed. Uncommitted work isn't shipped, so it isn't.
- **What is open.** Those whose record shows no shipment holding every skill the session applies to the file: its always-on skills, and each other skill that covers the path, the file as a new one, or a text it gained. A file already recorded asks nothing again, after a compaction or a restart too.
- **What the agent lacks.** Of the open files: the skills it hasn't had, and the files it doesn't answer for.
- **The mode** is the new gate's, read from the main branch of the repository being shipped. `refuse` stops the call, with the text of each skill and the list of files to check, and then counts the skills as had and the files as answered for. `warn` names both and lets the call go. `off` says nothing.
- **The record.** When the call goes ahead, each open file the agent answers for gets one shipment: the session's always-on skills and what the agent has had. While the agent lacks a skill, which `warn` lets go, it still answers for that content, so shipping it again with the skill is recorded too.
- **When it can't.** A launch file the hook can't read stops the call, as it stops every step where `[gates.skills.unread]` is `refuse`. What else it can't list or write stops nothing and is told to `tj report`, as every failure of the hook is. The content then has no record.

### 4.3 The records

- **Where.** `skills-checked/<two characters>/<name>` in TJ's state folder. The name is made from the path and the content ID, as the hook already names an agent's own file, so a lookup reads one small file.
- **What.** A line for each shipment, holding its skill names. Each is appended in one write, so two agents never merge into one shipment.
- **How long.** A record untouched for 90 days is removed, on the first write of a day. Shipping the content again brings it back.
- **Not in the store.** The hook never opens the store before a call is answered, and the store's schema is one running installations depend on.

### 4.4 The check, in `tj review`

- **When.** Once the change is listed and isn't empty: before a kept review is posted, a ticked box is applied or any status is set. A review that carries an earlier result to a new head is checked too.
- **The mode.** Read from `.tjentic/config.toml` at the base branch's tip, as the review's own settings are. Where the base isn't the default branch, the stricter of that and the clone's main branch holds, so a branch can't be reviewed under a setting it loosened. At `off` nothing more happens.
- **Its own setting.** A pull request into the default branch whose whole change is that file, and whose texts at its merge base and its head differ in nothing but this gate's table, isn't held. Its review comment says so.
- **The skills.** Those of the plugins this review applies, at the pins of the marketplace the base branch declares. The review holds them already, and now does so before this check. A skill whose text TJ can't read there is never asked for.
- **The files.** Each file the pull request adds or changes, as its head holds it. Not a deleted file, a submodule's pointer, or content the base branch's tip already holds at that path.
- **The rule.** A file needs every always-on skill, and each other skill that covers its path, it as a new file, or a text it gained. A file that needs none passes. Any other passes when one shipment in its record names them all.
- **The result.** `refuse` ends the run with exit code 2, as everything that stops a review before it concludes does. `warn` prints the same list and reviews, and nothing the check fails to read ends a run at `warn`.

### 4.5 What the agent is told

- **Inside a TJ session,** the hook's refusal comes first, at the push or at `tj review`: the whole text of each skill, through the field each client was measured to carry whole, then the files to check and the skills that apply to each.
- **From `tj review`,** the refusal in [the key code](#11-key-code): at most 20 files and then a count, each with what it lacks, and one instruction that clears every lack.

### 4.6 The way out

- **It ships at `warn`.** Nothing is refused until a repository's own pull request turns the gate to `refuse`, after its warnings were right.
- **Turning it down is never held to it.** The pull request that sets the gate back to `warn` changes only the gate's table. The hook decides that before anything else, and so does the review, so it can be pushed and passes whatever is wrong with the hook, the records or the check. It is still reviewed like any other, and its comment says it wasn't held. Then the fix, or the revert, merges as an ordinary pull request.
- **TJ's own misreadings never refuse.** Where TJ can't read the gates at the base branch, the skills at its pins, or one skill's text, the check isn't held for that part and the run says why. Only evidence about a file refuses: a record that is missing, short or unreadable.
- **The last resort is a person's:** the repository's ruleset on GitHub, as for a fault in `tj review` itself.
- **What this isn't.** It stops mistakes. An agent can already turn any gate down by an ordinary pull request, and a build made to skip the check would skip it. Holding a change to a gate to its owner's yes needs TJ's own App.

---

## 5. Options compared

<details>
<summary>Where the check sits</summary>

| Option | Decision |
| --- | --- |
| In `tj review`, before any status | Chosen: every merge already needs `review`, and TJ sets it |
| A second required status | Rejected: a ruleset change in every repository, and a second thing that can be missing |
| A CI job | Rejected: CI can't know what an agent had unless the evidence is committed, where anyone can write it |
| Only in the hook, at `gh pr merge` | Rejected: a session without the hook, or a hook that fails, is never asked |

</details>

<details>
<summary>Who writes the evidence, and when</summary>

| Option | Decision |
| --- | --- |
| The hook, at `git push` and `tj review` | Chosen: only the hook knows which agent, subagents included, makes a call, and it is the one way measured to put a skill's whole text in front of that agent |
| The hook, at every write or commit | Rejected: a file's final content exists only once it is committed, and the hook runs before the commit |
| `tj review` itself prints the skills and records that it did | Rejected: a command's output is cut by both clients, so the text wouldn't reliably arrive, and `tj review` can't tell a subagent from its parent |
| A command the agent runs to say it checked | Rejected: one more step to remember, and it proves less than the hook does |
| The hook leaves a note of what the caller holds, and `tj review` binds it to the pull request's files | Rejected: two records and a race between agents of one conversation, to save a checkout |

</details>

<details>
<summary>What the shipping agent is asked</summary>

| Option | Decision |
| --- | --- |
| The skills it lacks, and the files it doesn't answer for, for content with no record | Chosen: its own work passes silently, and nobody else's does |
| Only the skills it lacks | Rejected: an agent that has them would pass a file nobody read |
| To check every unrecorded file, its own too | Rejected: every push would be stopped once, and agents would learn to repeat it unread |
| Every file on the branch, recorded or not | Rejected: after each compaction the next push would give every skill again |
| Answering for a file for good once it wrote it | Rejected: someone else's later change to that file would pass unread |

</details>

<details>
<summary>What a record is keyed by, and where it lives</summary>

| Option | Decision |
| --- | --- |
| The file's path and content, in small files under the state folder | Chosen: valid across a merge of `main`, void after an edit, and no schema |
| The commit | Rejected: "Update branch" makes a new head nobody recorded |
| A table in the store | Rejected: the hook would open the store on every push |
| A commit trailer or Git notes | Rejected: public, loose from the content after a rebase, and no harder to forge |

</details>

<details>
<summary>Which skills count, and at which version</summary>

| Option | Decision |
| --- | --- |
| A skill by name, when its text was given or opened, plus the session's always-on skills | Chosen: the review's second pass already applies the current text to the change |
| The exact text at the base branch's pins | Rejected: every edit to a skill would send each open pull request back through a restart and a full re-read |
| A skill a warning only named | Rejected: its text never reached the agent |
| Only skills whose patterns match, leaving always-on skills out | Rejected: a record would no longer show which standards the session had |

</details>

<details>
<summary>The setting, and the way out of a fault</summary>

| Option | Decision |
| --- | --- |
| A new gate at `warn`, whose own setting is never held to it | Chosen: a trial before anything is refused, and a way out that can be tested |
| The mode of `[gates.skills.unread]` | Rejected: a second rule under one name, and every repository at `refuse` would start refusing at its next update |
| A build of the fix reviews its own pull request | Rejected as the way out: it needs a second session, signed in by a person |
| A flag, or a setting on the machine | Rejected: a refused agent would use it, and it leaves no trace in the repository |
| Exempting content the clone's own default branch holds | Rejected: a local branch can be ahead of the remote's, so a commit made there would pass unread |

</details>

---

## 6. What could go wrong

| Risk | What is done |
| --- | --- |
| A fault in the check blocks every merge | [The way out](#46-the-way-out), shown by a test that turns a faulty check down, reverts the fault and turns it up, with a hook that stops every shipping step |
| A pull request made outside a TJ session waits | By design. It says so, and a session checks the head out once |
| A command that commits and ships at once records the content from before the commit | The agent's own `tj review`, a call of its own, records it. Only a review from another folder is refused once |
| A compaction whose events never reach the hook leaves the agent's skills as had | Two events clear them, so both must be lost. Not fail-closed, and the docs say so |
| A client drops a given skill's text without compacting, or a subagent compacts | Not verified. The record would still name the skill |
| Another writer changes a file between an agent's write and its shipment | The agent isn't asked about it. Accepted: one writer a checkout is already the rule |
| After `tj restart`, work not yet pushed is the new launch's to check | It is stopped once for those files, and checks them |
| A pull request into a branch other than the default one returns a file to what the default branch had when they parted | The hook never lists it, so it can't be shipped at `refuse`. Accepted: nothing here merges that way |
| A stale local `main` leaves the hook at `warn` | The review reads the base branch's tip and refuses. Its instruction says to fetch |
| Codex on Windows sends a command TJ can't read | Then nothing is shipped and nothing recorded, so a repository there stays at `warn` until [#987](https://github.com/tjentic/tjentic/issues/987). The plain forms of both commands read the same |
| A first push in a session that has had nothing gets many skills at once | As a first commit does today. Not measured beyond what [#815](https://github.com/tjentic/tjentic/pull/815) measured |
| A hook that can't start, or never answers, lets the call through | The content then has no record, so its merge is refused. Claude can also be told to block such a call, with `onFailure`. It isn't: a `tj` that is missing or hangs would stop every edit and command, those that repair it too, and Codex has no such setting |
| The hook is slow on a large branch | Two Git queries and a small file for each changed file. Past 20 seconds the call is stopped once, and goes ahead unrecorded when it is made again |
| An agent writes a record itself | The same limit as the `review` status it could set |
| A new always-on skill, or a renamed skill, at the base branch's pins | Each open pull request's session restarts once. That is the old-pins case working |
| Work from another machine | Its records are there. Here, a TJ session ships the content once |
| An older `tj` can't read the new gate's table | The table reaches a repository's `main` only in the later pull request, after `tj` has updated itself |
| Load, alerts and subscribers | None: no service, and nothing reads the records but the hook and `tj review` |

---

## 7. The tests

Each runs the real `tj hook` and `tj review` against a repository, a stand-in for GitHub and plugins at pins, as `tests/it/hook.rs` and `tests/it/review.rs` do today. "Refused" means `tj review` exits 2 naming the file, and GitHub got no status.

| Done when | Case | What is observed |
| --- | --- | --- |
| 1, 2 | A session without the standards pushes, so no hook runs | Refused: nothing records the content |
| 2 | A session whose pins lack the skill writes the file and pushes through the hook | Refused, naming that skill |
| 2 | The hook can't tell what the push ships, as where the remote's default branch is unknown | The push goes ahead, then refused |
| 2 | The hook can't read its launch file | The push is stopped, naming the file and `tj restart` |
| 2 | A script run by name writes, commits and pushes a file | Refused. In a hooked session the same `tj review` is first stopped by the hook, naming the file to check |
| 2 | A skill is given, the conversation compacts, and the agent commits and pushes | The hook stops the push with the text again, on either event alone. With no hook at that push, refused |
| 2 | A hooked session ships two files, then a session that never got the hook changes one | Refused, naming only the changed file |
| 3 | An agent that has the skills ships a file it neither wrote nor committed | Stopped once, naming the file and the skills. The same call then goes ahead and records it |
| 3 | An agent ships a file, a session with no hook changes it, and the agent ships again | Stopped once, naming the file |
| 3 | Commits made on a local `main` before the branch was made | Listed, and asked about |
| 4 | Every lack, and more than 20 files | The text, as [the key code](#11-key-code) shows it |
| 5 | An agent holding the skills writes, pushes and reviews | `pending`, both passes and `success`, and no stop from the hook or the review |
| 5 | `main` is merged into the branch, once leaving a file as it was and once changing it | Passes, then refused naming that file |
| 5 | Content the base branch's tip already holds | Passes with no record |
| 1 | The mode is `warn`, `off` or unreadable at the base branch; a skill's text can't be read; a record can't be read at `warn` | The list and a review, nothing and a review, a line saying why and a review, that skill not asked for, and the file listed and a review |
| 1 | A record can't be read at `refuse`; two agents each held half of a file's skills; a skill a warning only named | Refused, each naming the lack |
| 1 | A pull request stacked on a branch that loosens the gate | Held at the default branch's mode |
| 6 | With a hook that stops every shipping step and records nothing: a pull request that only turns the gate down, then one that reverts the fault, then one that turns it up | The first is pushed and passes unheld, and its comment says so. The second passes at `warn`. The third passes unheld |
| 6 | A pull request that changes the gate's table and one other key, and one into a branch other than the default | Both held |
| 7 | Each client's own call for `git push` and `tj review`, an app's chat, and a launch file written before this | The same stop. A native case stops a real Claude and a real Codex once at `git push` |

Unit cases cover what `Unchecked::find` returns, what `only_sets_itself` accepts, that the records read back each shipment, and each form of `git push` and `tj review` the reader places.

---

## 8. Running it

| Step | What happens |
| --- | --- |
| 1 | It merges after [#1044](https://github.com/tjentic/tjentic/issues/1044), which changes the same hook. The gate is at `warn` everywhere |
| 2 | `tj` updates itself at its next command. A running session's hook is the updated `tj` from its next call, and starts recording |
| 3 | `tj review` prints what it would refuse. On this repository's real pull requests that list is checked: empty for work done in a TJ session, and right otherwise |
| 4 | A pull request of one line turns this repository to `refuse`. A real pull request is then shown refused, and passed once a TJ session ships it |
| 5 | Other repositories follow one at a time, each by its own pull request |

Rollback: a pull request that turns the gate down, which is never held, and then a revert of this one. The records folder can be deleted or left.

---

## 9. The delivery

One pull request, in this order. Each step builds and passes, and needs the one before it.

| Step | What | State | Cases |
| --- | --- | --- | --- |
| 1 | `Content`, and the two Git listings | Done | Unit |
| 2 | `Records` | Done | Unit |
| 3 | The hook: what it keeps for each agent, the launch's always-on skills, and the hook for any session with a skill | Done | The hook cases |
| 4 | The reader's `ships` and the shipping step | Done | The hook cases |
| 5 | The gate's table, `Unchecked`, `only_sets_itself` and the check in `tj review` | Done | The review cases |
| 6 | The native cases and the docs | Done | The rest |

The pull request that turns this repository to `refuse` is a second one, after step 3 of [Running it](#8-running-it).

---

## 10. Checklist answers

<details>
<summary>Rust design checklist</summary>

- **Crates.** Unchanged: one package.
- **Modules.** `domain/standards/content.rs` owns what one file of a commit is. `gates/skills/unchecked.rs` owns the rule, its `shipping.rs` and `merging.rs` what each step asks of it, and its `records.rs` the records folder. `agents/hook.rs` and `cli/review.rs` only ask it, so a caller other than a hook can too.
- **Visibility.** `Content`, `Records`, `Unchecked`, `Lack` and `only_sets_itself` are exported, as the other gates' types are, since `cli/` is the binary. `Worktree::ahead` is `pub(crate)`.
- **Wiring.** `main` passes the state folder, as it does to the hook today. The only clock read is the records' own ageing.
- **Names.** `content::Content`, `records::Records`, `unchecked::Unchecked`, `unchecked::Lack`: each, read at its call site, names its subject.
- **Values.** `Content` has no invariant beyond its parts: private fields, getters and a plain constructor.
- **Entities, aggregates, state, events.** None.
- **Behaviour.** Listing a branch's files belongs to `Worktree`, a pull request's to `Detached`, adding and reading to `Records`, finding and holding to `Unchecked`. `only_sets_itself` compares two commits' settings and has no receiver.
- **Ports.** None: the records are one folder with one implementation, and tests use a real temporary folder.
- **Wire and row types.** A record is lines of text, read and written only by `Records`. The launch's file gains a list of names that defaults to empty. No domain type gains serde.
- **Storage.** Not a database, so no persistence plugin, transaction or migration.
- **Error enums.** `AheadError` for the branch's listing, `ContentsError` for a pull request's and `RecordError` for the records, each naming the path with its cause as source. The hook maps both into its own error, and the review turns the gate's refusal into `anyhow` at `cli/`.
- **Panics.** None.
- **Crates compared.** None added. A record's file is named with `uuid`'s v5, as the hook does, and the two texts are compared with `toml`, which `gates.rs` uses.
- **Tests.** As [section 7](#7-the-tests): integration cases through the compiled `tj`, on real temporary repositories and folders.
- **Toolchain.** Unchanged, and no `unsafe`.

</details>

---

## 11. What isn't verified

The size of a refusal that carries every Rust skill at once, beyond what #815 measured; whether a client can drop a given skill's text without a compaction; whether a client tells the hook of a subagent's compaction; and what Codex on Windows sends as a command. Code read on `main` at `916397d2` with #1044's working change, 2 Jan 2027.
