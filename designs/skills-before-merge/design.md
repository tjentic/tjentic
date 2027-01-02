# No file merges that its skills never reached: design

| Fact | Value |
| --- | --- |
| Status | Proposed, 2 Jan 2027 |
| Level | Full: it changes what the review gate lets merge |
| Requirements | [The requirements](requirements.md) |
| Item | [#1056](https://github.com/tjentic/tjentic/issues/1056) |
| Builds on | [The review gate](../review-gate/design.md) and the gate before a step ([#815](https://github.com/tjentic/tjentic/pull/815)) |
| Scope | `tj` only: its hook, how it reads a command, the unread-skills gate and `tj review` |

### In 30 seconds

- An agent **ships** a file when it runs `git push` or `tj review` on a branch that changes it. TJ's hook now treats both as steps that write every file the branch changes, so the gate gives the agent each covering skill it lacks before the step.
- When the step goes ahead, the hook records, for each of those files as the last commit holds it, the skills that agent has.
- `tj review` looks up the record of each file the pull request changes. One that is missing, or short of a skill that covers the file, stops the review before any status, so GitHub refuses the merge.
- The hook, the records and the check are all in the running `tj`, so a build of the branch that fixes a fault reviews its own pull request.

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
    V->>G: Each record holds the skills that cover its file, so the review runs and sets the status
    Note over V,G: With a record missing or short of a skill, tj review stops before any status
```

### 1.1 Key code

```text
src/
├── shell.rs                     # changed: Reading::ships, each folder a command runs `git push` or `tj review` in
├── worktree.rs                  # changed: a branch's files and a pull request's, each with the ID of its content
├── domain/standards/content.rs  # new: Content, one file as a commit holds it
├── gates.rs                     # changed: Settings::read_at, the gates a commit sets
├── gates/skills/unread.rs       # changed: Unshipped, what breaks the rule at a merge
├── gates/skills/shipped.rs      # new: Records, what agents held when they shipped each content
├── agents/hook.rs               # changed: a shipping step covers the branch's files, and records them once it goes ahead
└── cli/review.rs                # changed: asks the gate once the change is listed, before any status
```

```rust
// domain/standards/content.rs
/// One file as a commit holds it: its path from the repository's root, and Git's ID of its bytes.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Content { path: String, blob: Oid }

// shell.rs
pub struct Reading {
    // …
    /// Each folder it runs `git push` or `tj review` in, placed as a commit's folder is.
    pub ships: Vec<PathBuf>,
}

// worktree.rs: both read `git diff --raw --no-abbrev -z --no-renames <base> <head>`.
impl Worktree {
    /// Each file the checked-out branch adds to the default branch or changes, as HEAD holds it.
    pub(crate) fn shipped(&self) -> Result<Vec<Content>, ShippedError> { … }
}
impl Detached {
    /// Each file `candidate` adds or changes, as its head holds it.
    pub fn contents(&self, candidate: &Candidate) -> Result<Vec<Content>, ChangeError> { … }
}

// gates/skills/shipped.rs
/// What agents held each time one shipped a content: a file for each, under `skills-shipped/` in
/// TJ's state folder, named from the content, with a skill's name on each line.
pub struct Records { folder: PathBuf }

impl Records {
    pub fn of(state: &Path) -> Self { … }
    /// Record that an agent holding `skills` shipped each of `contents`, adding to what is there.
    pub fn add(&self, contents: &[Content], skills: &BTreeSet<String>) -> io::Result<()> { … }
    /// The skills recorded for `content`: `None` where nothing is, or it can't be read.
    pub fn held(&self, content: &Content) -> Option<BTreeSet<String>> { … }
}

// gates/skills/unread.rs
/// Why a file of a pull request breaks the rule.
pub enum Lack<'a> {
    /// No session TJ started shipped this content.
    Unshipped,
    /// The agents that shipped it held none of these skills, which cover it.
    Unread(Vec<&'a Listed>),
}

/// The files of a pull request that no agent holding the skills that cover them shipped.
pub struct Unshipped<'a>(Vec<(&'a Content, Lack<'a>)>);

impl<'a> Unshipped<'a> {
    /// Those of `change`, given the `skills` the review applies; `None` when there are none.
    pub fn find(
        skills: &'a [Listed],
        change: &'a [Content],
        held: impl Fn(&Content) -> Option<BTreeSet<String>>,
    ) -> Option<Self> { … }
    /// Hold the pull request to the gate as its base branch sets it.
    pub fn hold(self, mode: Mode) -> Result<Option<Self>, Self> { … }
}
```

```text
$ tj review 12 --lane L4 --reason "a small fix"
tj: pull request #12 can't be reviewed yet: no agent holding the skills that cover these files shipped them as they are now
- src/report.rs: no session TJ started shipped this content
- docs/report/README.md: shipped without documentation:topic-page
Check out 3f2a9c1 in a session TJ started and run tj review there: TJ gives that agent each skill it lacks first, to check the files against. Where the same session is refused again, its plugins are older than the base branch's, so run tj restart first.
```

### 1.2 Decisions

| Decision | Status | Why | What it affects |
| --- | --- | --- | --- |
| `tj review` refuses, before any status, a pull request with a file whose record is missing or short of a covering skill | Proposed | `review` is the one check every merge already needs, and no status means no merge | What may merge |
| The setting is the `[gates.skills.unread]` mode the base branch sets: `refuse` refuses, `warn` says so and reviews, `off` does nothing | Proposed | One rule asked at two steps. No new setting, and no ruleset change | Repositories at `refuse`, which this one is |
| `git push` and `tj review` are steps the gate covers, for every file the branch changes | Proposed | The agent gets what it lacks before it ships, whoever wrote the file and whatever a compaction dropped | An agent can be stopped once at a push or a review |
| Every changed file needs a record, also one no skill covers | Proposed | A record shows a session TJ started with the standards shipped it, which is what holds the always-on skills | A pull request from outside a TJ session never passes |
| A record is keyed by the file's path and content, and names skills, at any version | Proposed | Merging `main` leaves it valid, and a later edit doesn't. Pins move every few hours, and the review applies the current text | What counts as held |
| The way out of a fault is a build of the fix, which reviews its own pull request. No flag or setting waives the check | Proposed | Nothing outside `tj` takes part, and an agent that is refused would reach for a waiver | What happens when the check is wrong |
| A refusal writes nothing on GitHub | Proposed | It needs no reviewer, and the caller is the one who can clear it | The pull request shows only a missing `review` |

---

## 2. Worked example

1. **An agent edits `src/report.rs` in a session TJ started.**
   - The gate gives it `rust:naming` before the edit, as it does today.
2. **The conversation compacts, and the agent edits the file again and commits.**
   - The commit counts every changed file, so the gate gives `rust:naming` again before it.
3. **The agent runs `git push`.**
   - The hook lists what the branch changes against the default branch: `src/report.rs`, content `91362b5`.
   - The agent has every skill that covers it, so the push goes ahead, and the hook adds the agent's skills to that content's record.
4. **The agent runs `tj review 12 --lane L4 --reason "a small fix"`.**
   - The hook records again, then `tj review` fetches the head and finds `src/report.rs` at `91362b5`.
   - The record holds `rust:naming` and every other skill that covers the path, so the review runs.
5. **GitHub's "Update branch" merges `main` in.**
   - The file's content is the same, so its record still answers, and the next `tj review` passes from any folder.
6. **A session without TJ's hook pushes a fix to the same file.**
   - Nothing recorded the new content, so `tj review` refuses, naming the file, until a session TJ started ships it.

---

## 3. The boundary

| Inside | Outside | Talks to |
| --- | --- | --- |
| Reading `git push` and `tj review` as shipping steps | Skills that cover no file, and the moments a skill can't name yet ([#1058](https://github.com/tjentic/tjentic/issues/1058)) | Git, for the branch's and the pull request's files |
| The records, and the hook writing them | Whether an agent followed a skill, which the review judges | TJ's state folder |
| The check in `tj review` and its refusal | A GitHub App of TJ's own, which would stop forgery ([#192](https://github.com/tjentic/tjentic/issues/192)) | The plugins the review holds at the base branch's pins |
| The docs of both, in `docs/project-standards/README.md` | Rulesets, which don't change | |

---

## 4. The plan

### 4.1 The shipping step, in the hook

- **What counts.** `git push`, placed as `git commit` is today, so `-C`, `--git-dir` and `--work-tree` name its checkout. And `tj review`, in the folder it runs in, whatever folder its program is in, so a build's own `target/debug/tj review` counts. Nothing else: `gh pr create` and `gh pr merge` change no content.
- **What it writes.** Every file that differs between the checkout's last commit and its merge base with the default branch. Uncommitted work isn't shipped, so it isn't counted. A stacked branch counts its parent's files too, which only asks for more.
- **The gate.** Those files join the step's own, so the gate refuses once with the text of each covering skill the agent lacks, warns or says nothing, as it does for any step.
- **The record.** When the hook lets the step go ahead, it adds the skills the agent has had, as its own record of them says, to the record of each of those contents. It does so in every mode, so `warn` can name what is truly missing.
- **When it can't.** What it can't list, or can't write, stops nothing and is told to `tj report`, as every failure of the hook is. The content then has no record, and the review refuses it.

### 4.2 The records

- **Where.** `skills-shipped/<two characters>/<name>` in TJ's state folder. The name is made from the path and the content ID, as the hook already names an agent's own record, so a lookup reads one small file.
- **What.** The names of the skills, a line each, appended in one write. An empty file says a session shipped the content holding none.
- **How long.** A record untouched for 90 days is removed, on the first write of a day. Shipping the content again brings it back.
- **Not in the store.** The hook never opens the store before a call is answered, and a schema that running installations depend on would need a migration for nothing.

### 4.3 The check, in `tj review`

- **When.** Once the change is listed and isn't empty: before a kept review is posted, a ticked box is applied or any status is set. A review that carries an earlier result to a new head is checked too.
- **The mode.** Read from `.tjentic/config.toml` at the base branch's tip, as the review's own settings are. Where it is `off`, nothing more happens.
- **The skills.** Those of the plugins this review applies, at the pins of the marketplace the base branch declares, which the review holds already. It holds them earlier now. An always-on skill is never asked for by name.
- **The files.** Each file the pull request adds or changes, as its head holds it. A deleted file and a submodule's pointer need nothing.
- **The rule.** Where those plugins list a skill that isn't always on, every such file needs a record, and the record must name every listed skill whose patterns match the path. Where they list none, sessions there have no hook, so nothing is asked.
- **The result.** `refuse` ends the run with exit code 2, as everything that stops a review before it concludes does. `warn` prints the same list and reviews.

### 4.4 What the agent is told

- **Inside a TJ session,** the gate's own refusal comes first, at the push or at `tj review`, with the whole text of each skill, through the field each client was measured to carry whole.
- **From `tj review`,** the refusal above: each file, at most 20 of them and then a count, with what it lacks. One instruction clears both lacks. A record short of a skill means the session's pins are older than the base branch's, so it names `tj restart`.

### 4.5 The way out

- **Nothing outside `tj` takes part.** The hook that writes, the records and the check are the running `tj`'s, and no ruleset, server or status of its own is involved.
- **So the fix reviews itself.** A development build starts without the update check, keeps its own state folder and gives the sessions it starts its own hook. The branch that fixes a fault is built, a session is started from that build in its checkout, and that session runs the build's `tj review` on its own pull request.
- **TJ's own misreadings never refuse.** Where the gates at the base branch can't be read, the check isn't held and the run says so, as the hook warns today. A record that can't be read counts as missing, and the next shipping step writes it again.
- **What stays blocked** until the fix merges is every other pull request in repositories at `refuse`. That is the fail-closed side, and it is short: `tj` updates itself at the next command.
- **No waiver.** A flag or a setting that skips the check would be the first thing a refused agent finds.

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
| The hook, at every write | Rejected: a file's final content exists only once it is committed, and a later edit would need the record again |
| `tj review` itself prints the skills and records that it did | Rejected: a command's output is cut by both clients, so the text wouldn't reliably arrive, and `tj review` can't tell a subagent from its parent |
| A command the agent runs to say it checked | Rejected: one more step to remember, and it proves less than the gate does |
| The hook leaves a note of what the caller holds, and `tj review` binds it to the pull request's files | Rejected: two records and a race between agents of one conversation, to save a checkout |

</details>

<details>
<summary>What a record is keyed by, and where it lives</summary>

| Option | Decision |
| --- | --- |
| The file's path and content, in small files under the state folder | Chosen: valid across a merge of `main`, void after an edit, and no schema |
| The commit | Rejected: "Update branch" makes a new head nobody recorded |
| A table in the store | Rejected: the hook would open the store on every push, and the schema is one running installations depend on |
| A commit trailer or Git notes | Rejected: public, loose from the content after a rebase, and no harder to forge |

</details>

<details>
<summary>Which version of a skill counts</summary>

| Option | Decision |
| --- | --- |
| Its name, at any version | Chosen: the review's second pass already applies the current text to the change |
| The exact text at the base branch's pins | Rejected: every edit to a skill would send each open pull request back through a restart and a full re-read |

</details>

<details>
<summary>The way out of a fault</summary>

| Option | Decision |
| --- | --- |
| A build of the fix reviews its own pull request | Chosen: needs nothing new, and can't be taken by mistake |
| Turning the mode down | Not enough alone: the mode is read from the base branch, so that is a pull request the fault also blocks |
| A flag, or a setting on the machine | Rejected: a refused agent would use it |
| Not checking a pull request that only changes the setting | Rejected: an agent could then switch the check off in one unchecked step |

</details>

---

## 6. What could go wrong

| Risk | What is done |
| --- | --- |
| A fault in the check blocks every merge | [The way out](#45-the-way-out), shown by a test and by reviewing this design's own pull request with its own build |
| A command that commits and ships at once records the content from before the commit | `tj review` refuses once, naming the file, and the same run again records it. No reviewer ran and nothing was posted |
| `tj review` run from a folder that isn't at the head, such as for a Renovate dependency update | Refused with the instruction to check the head out. The cost is accepted: someone holding the skills then owns that content |
| A first push in a session that has had nothing gets many skills at once | As a first commit does today. Not measured beyond what [#815](https://github.com/tjentic/tjentic/pull/815) measured |
| The hook is slow on a large branch | Two Git queries. Past 20 seconds the call goes ahead unrecorded, and the review refuses |
| An agent writes a record itself | The same limit as the `review` status it could set: this stops mistakes until TJ has its own App |
| Names recorded under `warn`, where the agent was only told to open a skill, still answer after a move to `refuse` | For unchanged content and at most 90 days. Accepted |
| A subagent that lacks the always-on skills ships | A record still implies them. [#788](https://github.com/tjentic/tjentic/issues/788) has that gap |
| Work from another machine | Its records are there. Here, a TJ session ships the content once |
| Two writers of one record | Each appends whole lines in one write. A record cut short only names fewer skills, which refuses |
| Pull requests open when this ships | Each passes at its next `tj review` from a TJ session at its head. A session without the hook needs `tj restart` |
| Load, alerts and subscribers | None: no service, and nothing reads the records but `tj review` |

---

## 7. The tests

Each runs the real `tj hook` and `tj review` against a repository, a stand-in for GitHub and plugins at pins, as `tests/it/hook.rs` and `tests/it/review.rs` do today.

| Done when | Case | What is observed |
| --- | --- | --- |
| 1, 2 | A session without the standards pushes, so no hook runs | `tj review` exits 2 naming the file, and GitHub got no status |
| 2 | A session on pins where the skill didn't yet cover the file pushes through the hook | Refused, naming that skill and `tj restart` |
| 2 | The hook fails on the push, on a launch file it can't read | The push goes ahead, and the review refuses |
| 2 | A script run by name writes a file, which is committed and pushed | The hook lets the script through, then stops the push with the skill's text |
| 2 | A skill is given, the conversation compacts, and the agent commits and pushes | The hook stops the push again with the text |
| 2 | A hooked session ships two files, then a session that never got the hook changes one | Refused, naming only the changed file |
| 3 | The refusal, with both lacks and more than 20 files | The text, as [the key code](#11-key-code) shows it |
| 4 | An agent holding the skills pushes and reviews | `pending`, both passes and `success`, with no refusal |
| 4 | `main` is merged into the branch, once leaving a file as it was and once changing it | Passes, then refuses naming that file |
| 1 | The mode is `warn`, `off` or unreadable at the base branch | The list and a review, nothing and a review, a line saying why and a review |
| 5 | A `tj` with its own state folder ships and reviews while the installed one's folder holds no record | Passes with its own records |
| 6 | Each client's own call for `git push` and `tj review`, and an app's chat | The same refusal. A native case stops a real Claude and a real Codex once at `git push` |

Unit cases cover what `Unshipped::find` returns, the records read back what was added, and each form of `git push` and `tj review` the reader places.

---

## 8. Running it

| Step | What happens |
| --- | --- |
| 1 | It merges after [#1044](https://github.com/tjentic/tjentic/issues/1044), which changes the same hook |
| 2 | `tj` updates itself at its next command. A running session's hook is the updated `tj` from its next call |
| 3 | In each repository at `refuse`, every `tj review` holds the check from then on. Nothing is set anywhere |
| 4 | This design's own pull request is reviewed once by its own build, refused and then passed, before it merges |

Rollback: revert the pull request. `tj` updates itself to the revert, and the records folder can be deleted or left.

---

## 9. The delivery

One pull request, in this order, each step building and passing:

| Step | What | Cases |
| --- | --- | --- |
| 1 | `Content`, and the two Git listings | Unit |
| 2 | `Records` | Unit |
| 3 | The reader's `ships`, the hook's shipping step and its record | The hook cases |
| 4 | `Unshipped`, the gates at a commit, and the check in `tj review` | The review cases |
| 5 | The way out, the native cases and the docs | The rest |

---

## 10. Checklist answers

<details>
<summary>Rust design checklist</summary>

- **Crates.** Unchanged: one package.
- **Modules.** `domain/standards/content.rs` owns what a shipped file is. `gates/skills/shipped.rs` owns the records folder. `gates/skills/unread.rs` owns the rule at both steps. `agents/hook.rs` and `cli/review.rs` only ask it.
- **Visibility.** `Content`, `Records`, `Unshipped` and `Lack` are exported, as the gate's other types are, since `cli/` is the binary. `Worktree::shipped` is `pub(crate)`.
- **Wiring.** `main` passes the state folder, as it does to the hook today. No clock is read outside the records' own ageing.
- **Names.** `content::Content`, `shipped::Records`, `unread::Unshipped`, `unread::Lack`: each read at its call site names its subject.
- **Values.** `Content` has no invariant beyond its parts, so its fields are private with getters and a plain constructor.
- **Entities, aggregates, state, events.** None.
- **Behaviour.** Listing a branch's files belongs to `Worktree`, a pull request's to `Detached`, adding and reading to `Records`, finding and holding to `Unshipped`.
- **Ports.** None: the records are one folder with one implementation, and tests use a real temporary folder.
- **Wire and row types.** A record is lines of text, read and written only by `Records`. No domain type gains serde.
- **Storage.** Not a database, so no persistence plugin, transaction or migration.
- **Error enums.** `ShippedError` for the branch's listing. `Records::add` returns the I/O error, which the hook maps into its own `HookError::Record`. The review's refusal is the gate's own type, turned into `anyhow` at `cli/`.
- **Panics.** None.
- **Crates compared.** None added. The name of a record's file uses `uuid`'s v5, as the hook does.
- **Tests.** As [section 7](#7-the-tests): integration cases through the compiled `tj`, on real temporary repositories and folders.
- **Toolchain.** Unchanged, and no `unsafe`.

</details>

---

## 11. Open questions

- [ ] Whether the [requirements](requirements.md) and this page's high-level design are accepted (owner: Tommy)

Not verified: the size of a refusal that carries every Rust skill at once, beyond what #815 measured, and Codex on Windows, whose PowerShell commands TJ doesn't read yet ([#987](https://github.com/tjentic/tjentic/issues/987)). Code read on `main` at `916397d2` with #1044's working change, 2 Jan 2027.
