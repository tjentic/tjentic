# Design: every skill arrives when it's needed

| Fact | Value |
| --- | --- |
| Status | Built 2 Jan 2027, as accepted that day, in [#1133](https://github.com/tjentic/tjentic/pull/1133), [#1143](https://github.com/tjentic/tjentic/pull/1143), [the template's #129](https://github.com/tommystandards/plugin-template/pull/129) and one pull request for each publisher |
| Requirements | [The requirements](requirements.md) |
| Item | [#1058](https://github.com/tjentic/tjentic/issues/1058) |
| Builds on | The gate before a step ([#815](https://github.com/tjentic/tjentic/pull/815)), and skills given back after a compaction ([#1063](https://github.com/tjentic/tjentic/pull/1063)) |
| Scope | TJ's format, its check and its hook here, then the template, then each publisher's skills |

### In 30 seconds

- A skill says when it loads, in TJ's **format**. One module of TJ decides which skills some work needs and which an agent has. Everything else in TJ asks it.
- TJ's **hook** is the small part that Claude and Codex run before each step an agent takes. It asks that module, and stops a step once to give the text of the skills the agent lacks.
- A **moment** names something an agent can do in several ways. TJ knows the ways, in each client and app, so a skill doesn't list them.
- TJ also looks for phrases in each message before it reaches the agent: with the hook in a terminal, and from outside the client in an app.

---

## 1. How a skill arrives

```mermaid
sequenceDiagram
    participant S as Sam, who<br/>develops TJentic
    participant C as The client, Claude or Codex,<br/>running Sam's agent
    participant H as TJ's hook
    S->>C: Writes "Why did you make exports lose rows?"
    C->>H: Shows the message before the agent reads it
    H-->>C: Adds the text of tjentic:mistakes, which names the phrase "why did you"
    C->>H: Asks before the agent writes src/export.rs, its first file
    H-->>C: Stops the write once, with design:levels, which names plan, and rust:naming, which names **/*.rs
    C->>H: Asks again, and the write goes through
    C->>H: Asks before the agent opens a pull request with the app's own tool
    H-->>C: Stops it once, with dev:pull-requests, which names gh pr create
```

### 1.1 The format and its check

The [keys](requirements.md#1-what-an-agent-is-given-and-when) say what an agent is doing. None names a hook, a client or a kind of skill, so another way to enforce them changes no skill. A tool is named `server/tool`, as in `mail/send_*`, whatever each client calls it.

```text
$ tj skills check        # a publisher's CI runs it over every plugin in the repository
plugins/acme/skills/conventions/tides/SKILL.md: say when this skill loads, with always-on,
  covers-files, covers-new-files, covers-text, covers-commands, covers-tools, covers-moments
  or covers-phrases
plugins/acme/skills/tasks/forecast/SKILL.md: not-on: writing prices.csv brings this skill

$ tj skills for write tests/it/export.rs           # which skills a step gets, and what brings each
dev:testing              **/tests/**
rust:integration-tests   **/tests/**/*.rs
…
```

`tj skills for` takes the words a proof uses: `write`, `create`, `run`, `use` or `say`, and `--text` for what a file gains.

A skill's folder says what it is: TJ's reviews hold a change to each one in `skills/conventions/`, and `skills/tasks/` holds procedures.

### 1.2 What shows each moment

| Moment | In both clients | Besides |
| --- | --- | --- |
| `plan` | The first file it writes | Claude: it puts a plan to its user in plan mode |
| `review` | `gh pr diff` | Claude: its built-in review. Codex: `codex review` |
| `findings` | `tj review`; `gh pr view` with comments or reviews; `gh api` on a pull request's or an issue's comments, one or all, or its reviews | The app's tool that reads a pull request |
| `failed-check` | `gh pr checks`, `gh run view`, `gh run rerun`; `gh api` on a run, its jobs or their logs | The app's tools for a check's log and rerun |
| `report` | `git push`; `gh pr create`, `ready` or `merge`; `gh issue close` | The app's tools for the same |

### 1.3 Key code

```text
src/
├── skills.rs                     # new: the one owner of which skills some work needs
├── skills/held.rs                # new: which of them an agent has, moved from agents/hook.rs
├── domain/standards/moment.rs    # new: the moments, and the steps that show each
├── domain/standards/proof.rs     # new: a skill's two steps, and whether its keys agree
├── domain/standards/coverage.rs  # changed: a skill's new files, text, tools, moments and phrases
├── domain/standards/step.rs      # changed: the text it adds to each file, whether the file is new, and the tool it uses
├── plugins/revisions/keys.rs     # new: reads the keys and the proof, for a session and for the check
├── project/skills.rs             # new: the skills a project selects, for `tj skills for` and `tj selection`
├── plugins/format.rs             # new: what in a repository's plugins breaks the format
├── plugins/example.rs            # new: reads an example, for a proof and for `tj skills for`
├── cli/skills.rs                 # new: `tj skills check` and `tj skills for`
├── cli/hook.rs                   # changed: refuses, instead of saying nothing, when it can't read what it was given
├── agents/hook.rs                # changed: asks `skills`, answers a message, and says what failed
├── agents/hook/call.rs           # new: what a client tells the hook of a call or a message, as a step
├── agents/claude.rs, codex/      # changed: run the hook on messages, on those tools and, in Claude, after each reply's steps
├── agents/relay/                 # changed: in an app, adds a message's skills and says when a reply's steps are answered
├── app/t3code/standing.rs        # new: which command each of the app's own tools stands for
├── tools.rs                      # new: which command each of TJ's own tools and the app's stands for
├── gates/skills.rs               # changed: this gate alone is `refuse` by default, also when its settings can't be read
└── gates/skills/unread.rs        # changed: takes what `skills` says a step lacks, and decides nothing itself
.github/actions/check-skills/     # new: `tj skills check` in a publisher's GitHub Actions
docs/skill-format/README.md       # new: the format, for anyone who publishes skills
docs/project-standards/README.md  # changed: links to it, and says what the new default and a fault do
docs/architecture/README.md       # changed: when the hook runs, and the new module
```

```rust
// skills.rs: what every caller uses, and all it needs
/// The skills a session selected.
pub struct Selected { … }

/// Work, however its caller saw it.
pub enum Work<'a> {
    /// What an agent is about to do.
    Step(&'a Step),
    /// What its user wrote.
    Message(&'a str),
    /// What is already written, such as a pull request's files.
    Change(&'a [Written]),
}

/// A skill some work needs, and which of its keys the work matches.
pub struct Need<'a> { pub skill: &'a Listed, pub by: Vec<Reason<'a>> }

impl Selected {
    pub fn needed<'a>(&'a self, work: &Work<'a>) -> Vec<Need<'a>> { … }
}

// skills/held.rs
/// The skills one agent has had, for as long as its conversation can be opened again, and the
/// calls it was stopped for once. It has a skill once the model was sent its text.
pub struct Held { … }

/// What a skill's text goes with, by a name that the same call or message gives again.
pub enum With { Step(Uuid), Message(Uuid) }

impl Held {
    /// Those the agent hasn't read. A message's own runs are each told the same ones, and the
    /// same call again means the agent read why it was stopped.
    pub fn lacks(&self, skills: &Selected, with: With) -> Result<Selected, AccessError> { … }
    /// Their text goes to the model, or it opened them itself. Gives those whose text isn't
    /// already on its way: each is then one to remember or to miss.
    pub fn give<'a>(&self, skills: &[&'a Listed], with: With) -> Result<Vec<&'a Listed>, AccessError> { … }
    /// The conversation has their text, so they are given again once it compacts.
    pub fn remember(&self, skills: &[&Listed]) -> Result<(), AccessError> { … }
    /// Their text couldn't be given. They stop no other step, and never count as read.
    pub fn miss(&self, skills: impl IntoIterator<Item = String>) -> Result<(), AccessError> { … }
    /// A warning names these to the agent, which it does once. It still lacks them.
    pub fn tell(&self, names: impl IntoIterator<Item = String>) -> Result<(), AccessError> { … }
    /// A reply's steps are all answered, so the model reads what was given before its next one.
    pub fn answered(&self) -> Result<(), AccessError> { … }
    /// Whether this same call, its tool, what it runs or writes, and its folder, was stopped
    /// before. It counts from now.
    pub fn stopped(&self, call: Uuid) -> Result<bool, AccessError> { … }
    /// The conversation lost their text. Gives those to send again at once: the ones it had that
    /// name something no later step is sure to repeat, the same ones each time it is asked.
    pub fn compacted<'a>(&self, skills: &'a Selected) -> Result<Vec<&'a Listed>, AccessError> { … }
    /// This conversation is a copy, so it has what `other` had.
    pub fn copy(&self, other: &Held) -> Result<(), AccessError> { … }
}
```

| Caller | Asks |
| --- | --- |
| The hook, before a step | `selected.needed(&Work::Step(&step))`, of those `held.lacks`, then gives what comes back |
| The hook, on a message, or TJ's relay in an app's Codex chat | The same, with `Work::Message` |
| The hook, when an agent opened a skill itself | `held.give` and `held.remember`, and nothing is printed |
| The hook after a reply's steps, or the relay | `held.answered()` |
| The merge lock of [#1056](https://github.com/tjentic/tjentic/issues/1056) | `needed`, with `Work::Change`, against its own record of what each agent held |
| `tj skills for` | `needed` alone |
| An interceptor ([#884](https://github.com/tjentic/tjentic/issues/884)), or anything later | The same two calls as the hook |

```rust
// domain/standards/moment.rs
/// Something an agent does that no one file or command shows, by the name a skill gives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Display, EnumString)]
#[strum(serialize_all = "kebab-case")]
pub enum Moment { Plan, Review, Findings, FailedCheck, Report }

// domain/standards/proof.rs
/// A step that must bring a skill, and one that must not.
pub struct Proof { loads_on: Example, not_on: Example }

pub enum Example { Step { said: String, step: Step }, Message(String) }

impl Proof {
    pub fn test(&self, coverage: &Coverage) -> Result<(), Mismatch> { … }
}

// domain/standards/step.rs
/// A change to one file: the text it adds, never the whole file. `new` until the file is where
/// its branch left the main one, for a step as for a pull request.
pub struct Written { path: String, new: bool, text: String }

// tools.rs, for the hook and for an author's example
/// The commands a call to a tool of TJ's or of an app stands for, by its server, name and input.
pub fn stands_for(server: &str, tool: &str, input: &Value) -> Vec<&'static [&'static str]> { … }
```

### 1.4 Decisions

All were accepted on 2 Jan 2027.

| # | Decision | Why | What it costs |
| --- | --- | --- | --- |
| 1 | `refuse` becomes the default of `[gates.skills.unread]` | At `warn` TJ only names the skill, and every repository that sets nothing is on it | Each skill stops one step, once, in every repository. One can still set `warn` or `off` |
| 2 | When TJ can't tell which skills a step needs, it stops the step and says what failed and how to go on. Where the gate is `warn` or `off`, a fault only warns, or says nothing | Otherwise work goes on without its rules, and only `tj report` knows. TJ writes the refusal itself when it fails, since both clients take silence as a yes | [A fault in TJ](#51-when-tj-cant-tell) stops a session's work until it's fixed, or until you open the client without TJ |
| 3 | TJ owns the format and checks it, and each skill carries its proof. A plugin without them still loads | One rule for any publisher, and no skill that only looks right | Every publisher's CI installs `tj`, and each of today's skills needs two lines |
| 4 | A skill's folder says whether it is a convention or a task, not a key such as `kind` | TJ's reviews and today's publishers already use the folders, and a key could contradict them | A publisher with other folders moves its skills |
| 5 | A skill can name text being added to some files | 6 of the 85 can't be told apart by file, such as those for tests inside a Rust source file | TJ can't see text that a script writes until it is committed |
| 6 | The report rules arrive before the agent first pushes, merges or closes something | When it stops talking, you'd see the wrong report first, then a second one | An answer with nothing written or pushed gets none |
| 7 | Phrases in your messages load skills | Nothing else shows a complaint or a wish to learn | A phrase can match by chance, or be worded another way |
| 8 | 10 of 15 always-on skills leave every conversation's start, and one of them, `agent:skills`, is deleted | 7,109 words become 2,984, and their own steps bring the rest | [What a Rust change then reads](#5-what-could-go-wrong). Without TJ they load by description alone. `dev:review` takes over the one rule of `agent:skills` still needed: open the skills of what you review |

---

## 2. Worked example

1. **Sam writes "Why did you make exports lose rows?"** The agent reads `tjentic:mistakes` with it.
2. **The agent finds the cause and writes `src/export.rs`.**
   - It is the first file, so the write is `plan`, and it is Rust. Both sets of skills come in one stop.
   - No Python or workflow skill comes, since no such file is written.
3. **It adds a test to `src/export.rs`.** The text holds `#[test]`, so `dev:testing` and `rust:unit-tests` come now. In a Markdown page the same text brings neither.
4. **It pushes, then opens a pull request with the app's tool.** The tool counts as `gh pr create`, so `dev:pull-requests` comes first.
5. **The conversation compacts, and the agent merges.** That is `report`, so `dev:delivery`, which came at the first file, comes again before the merge.

---

## 3. Every skill, proved

We wrote a proof for each skill here from what it is about, and ran them through a trial of the matching rules:

| | Right | Wrong |
| --- | --- | --- |
| What skills say today | 47 of 85 | 35 don't arrive, 9 of them always on today, and 3 arrive when they shouldn't |
| This design without `covers-text` | 79 | `dev:logging`, `dev:testing`, `documentation:diagram`, `diesel:persistence`, `rust:persistence`, `rust:unit-tests` |
| This design | 85 | None |

- With today's keys, the trial and the installed `tj hook` gave the same skills for all 58 files and commands in the proofs, in both clients.
- A made-up skill about tide tables, alone in an empty repository, loaded through that hook on its file and its command, and on nothing else tried.

**What changes for each skill.** Each publisher settles its own words.

| Skill | Names |
| --- | --- |
| `design:levels`, `design:preflight`, `personal:replacements`, `personal:delivery`, `agent:solution-assessment` | `plan` |
| `dev:delivery` | `plan`, `report` |
| `rust:code-excerpts` | `report` |
| `design:review`, `documentation:review`, `dev:review` | `review` |
| `dev:respond-comments` | `findings` |
| `dev:verification` | `failed-check` |
| `design:write`, `rust:design-checklist` | New files: `designs/**/*.md` |
| `agent:naming`, `documentation:document-kinds` | New files: any, and any Markdown |
| `template:new-plugin`, `template:naming`, `template:new-skill` | New files: a plugin's manifest, and a skill for the other two |
| `dev:testing`, `rust:unit-tests`, `dev:logging`, `documentation:diagram`, `diesel:persistence`, `rust:persistence` | Text, such as `#[test]`, `tracing::` and `diesel::` in Rust files, and a `mermaid` block in Markdown. The storage skills also take storage folders, where an edit often names no library |
| `tjentic:mistakes`, `tjentic:legacy`, `learning:explain`, `learning:quiz`, `dev:adopting-conventions` | Phrases, such as "why did you", "TJ Agents", "teach me", "quiz me" and "from now on" |
| `dev:refactors` | The commands that create or edit a work item |
| `agent:lanes` | `plan`, `review`, and `tj lane`, `tj handoff` and `tj fork` |
| `github:authority` | The commands that write to GitHub |
| `dev:modelling`, `dev:workarounds`, and `code-style`, `naming`, `domain-design` and `error-handling` of `rust` | Code files |

**What can't be made to load this way:**

| Skill or work | Why | So |
| --- | --- | --- |
| `personal:approval`, `personal:defects`, `tjentic:overview`, `tjentic:concepts` | They shape what an agent decides or says before any step | Always on |
| `agent:mistakes` | A complaint can be worded in any way | Always on |
| The five skills that name phrases | The same, but missing one costs less | They load on the usual words |
| Any skill that names text, such as the testing skills or `documentation:diagram`, when an agent changes a line inside a test, diagram or query that is already there | The change doesn't add `#[test]`, `mermaid` or anything else that says what it is in | Missed there. They load when one is added, the testing skills anywhere in `tests/`, and the storage skills anywhere in a storage folder |
| `rust:code-excerpts`, when a push holds no Rust | A moment shows no language | It comes anyway: 102 words, once |
| `rust:code-excerpts`, when an answer quotes Rust and nothing is pushed | Nothing shows an answer before you see it | Missed |
| A subject's skills, when an agent reviews by reading | Reading shows no intent, and a large change would bring most skills | `tj review` gives its reviewer the conventions. An agent reviewing by itself gets the review skills, and `dev:review` tells it to open the subject's |

---

## 4. Options

<details>
<summary>How does a skill prove it loads?</summary>

| Option | For | Against | Decision |
| --- | --- | --- | --- |
| Its own two steps, run by the check | Works for any subject, sits beside the keys, and needs no model | It proves two steps, not every one. `tj skills for` shows the rest | Chosen |
| A list of cases in TJ | One place to read | TJ would have to know each publisher's skills | Rejected |
| A real agent doing a task | Nearest to use | Slow, costs money, and differs from run to run | Rejected for CI. The template still asks for it once |

</details>

<details>
<summary>Who checks the format?</summary>

| Option | For | Against | Decision |
| --- | --- | --- | --- |
| A `tj` command | The same reader as a session's. Any publisher, any CI | CI installs `tj`, as this repository's installs its Rust checker | Chosen |
| `plugin-template`'s Python check, as today | Exists | One family's tool, and a second reader to keep the same | Rejected |
| A published JSON Schema | Editors can read it | It can't run a proof | Rejected |

</details>

<details>
<summary>Who decides which skills some work needs?</summary>

| Option | For | Against | Decision |
| --- | --- | --- | --- |
| One module, given the work as a value | Any caller, and a test, gets the same answer without a client | The hook's record moves, in code other work is changing | Chosen |
| The hook, as today | Nothing moves | The merge lock and anything later repeat the rule | Rejected |
| A process that callers ask | Works outside TJ's code | It can be down, and nothing outside TJ asks yet | Rejected |

</details>

<details>
<summary>How can a skill say "when planning"?</summary>

| Option | For | Against | Decision |
| --- | --- | --- | --- |
| It names a moment that TJ knows | One word, both clients, any app. The check refuses a misspelling | A new moment needs a TJ release | Chosen |
| It lists every command and tool | Nothing new in TJ | Each skill repeats the list, and misses what an app adds, as `gh pr merge` does today | Rejected |
| It names the client's own events | No list in TJ | Written twice, and breaks when a client changes | Rejected |
| The repository maps moments to skills | It does for `[review]` and `[lanes]` | Every repository repeats what the publisher knows | Rejected |
| A small model picks skills for each message | Covers anything a description says | Costs each message time and money, and is wrong sometimes with no reason to show | Rejected |
| Every skill is always on | Nothing is missed | About 43,000 words in every conversation | Rejected |

A session's start isn't a moment, since `always-on` already is one.

</details>

---

## 5. What could go wrong

| Question | Answer |
| --- | --- |
| How much does an agent read? | One that changes nothing: 2,984 words at the start, not 7,109. One that writes a Rust file: about 13,400 in all, not 10,528, because planning rules it had to open itself now arrive. Each subagent that writes pays for its own |
| An agent sends several steps in one reply | Each that needs a skill is stopped until the model has read it. The first stop brings the text. The others only name the skill, so it's read once |
| How does TJ know the model has read it? | Claude's `PostToolBatch` event says when a reply's steps are all answered, and so does Codex to TJ's relay in an app, as `thread/tokenUsage/updated`. The same call made again says so too, since an agent repeats a call only once it has read why it was stopped. Codex in a terminal says nothing, so there only the first is stopped, as today |
| The client never says it, as in a session an older `tj` opened | Five minutes after the text was given count as read, so no step is stopped for ever. A reply that runs longer than that can write a later file before the agent has read its skill |
| A project turns every hook off in Claude's settings | TJ's goes too, even in the middle of a session. [#884](https://github.com/tjentic/tjentic/issues/884) decides whether TJ overrides that |
| What brings a skill back after a compaction? | Its next step. One that names any new file, text, phrase, `review`, `findings` or `failed-check` is given back at once, as an opened skill is today, since no later step may come |
| A message's skills are too long for Claude, which cuts at 10,000 characters | They go in parts, each from its own run of the hook. Each run works out the same list, since a skill given with this message still counts as lacking for the message's other runs, and gives its own part of it. For the agent's steps it counts as read at once |
| A message waits in Codex's queue, or joins its running turn, while the agent works | Codex takes no added text with it. TJ's relay adds the text to the conversation first, so it is there before the message. It counts as read once Codex took it, as the text with any other message does |
| Which messages are searched for phrases? | Only what a user typed: not text they pasted, where the client marks it, a handoff's task, a subagent's prompt or another agent's message. Text that no client marks as pasted is searched, which costs only the extra text |
| How long is a file new? | Until the main branch has it where this branch left it. Another agent that goes on with the page gets the same skills, and the merge lock asks for no others. `tj skills for write` takes the file as one the main branch has, and `create` as new |
| What does a phrase do at `warn` or `off`? | As a step does: names the skill once, or nothing |
| `tj` updates under an open session | The new keys are empty when a saved session lacks them |
| A publisher is ahead of an installed `tj` | An unknown moment or key, or one written wrong, gives nothing: the session starts, and `tj selection` and `tj report` name the skill. `tj skills check` is what refuses it |
| A repository is surprised by the new default | The refusal says what to do, and the same call then goes through. The release note names the setting |
| The merge lock of [#1056](https://github.com/tjentic/tjentic/issues/1056) asks which skills a file needs | Files, new files and text count. A moment or a phrase leaves nothing in a pull request |

### 5.1 When TJ can't tell

This is at `refuse`. At `warn` the step goes on with a warning, and at `off` with nothing. Where TJ can't read which folder a session started in, the step's own folder says which. A fault never holds back a message or a reply that is done: it is only recorded.

| What happened | What TJ does | How to go on |
| --- | --- | --- |
| It can't read a call, or a command only zsh accepts. It can't tell which files a commit holds. It runs out of its own 20 seconds, or fails inside | Stops that call once and says so. A command or a commit goes ahead where the agent has every skill a step could need | Write it more plainly, or send the same call again |
| What the client sent can't be read at all | Stops it once, known by what it gives its tool, as the client sent that. It goes ahead where nothing can remember that | Send the same call again |
| A skill's own file is gone or unreadable | Stops one call, naming the file. The skill then stops no other, though nothing says the agent read it | Send the same call again. `tj restart` brings the file back |
| It can't read the session's skills | Stops each step, naming the file and the error, except a `tj` command, TJ's own tools and opening a skill | `tj restart` writes them again. A person can open `claude` or `codex` itself, where TJ's hook doesn't run |
| The launch is over while its agent works on, as when an app closes a Codex chat in the middle of a turn | Nothing: what the agent had went with it, and no step could bring it back | Nothing to do |
| It can't read its record of what the agent has had | Starts the record again, so the agent gets its skills once more | Nothing to do |
| It can't write that record, as on a full disk | Stops each step that needs a skill, naming the file and the error. Every other step goes on | Free the disk |
| It can't read the gate's setting, so nothing says what the repository chose | Uses `refuse`, since the skills are still known, whatever the setting says | Fix the setting it names |
| `tj` is missing, or is killed | Nothing: it isn't there to answer, and the client goes on | [#884](https://github.com/tjentic/tjentic/issues/884) decides whether that should stop a step too |

`tj report` lists each different fault of a session, not only its first.

---

## 6. Tests

| # | Case | [Done when](requirements.md#4-done-when) |
| --- | --- | --- |
| 1 | The check fails on a skill with no key, no proof, a proof that comes out wrong either way, `covers-moments: [planning]`, and one in `skills/rules/` | 1 |
| 2 | Each publisher's CI passes with every skill's proof, and after step 4 the check counts 5 always-on skills | 2 |
| 3 | A made-up publisher, written only from the format's page, in a repository with no other standards: its skill loads on its step and not on another, under two different names | 3 |
| 4 | With skills for two languages, a file in each brings only its own, and a file in a third brings neither and goes ahead | 4 |
| 5 | For each moment, a native case in each client takes the step without having opened the skill, and finds its last line in the next request. It fails with the moment removed | 5 |
| 6 | The same for a new file, a text, a phrase and a made-up server's tool, with files both written and committed, with the step that must not bring each | 6 |
| 7 | The app's merge, create and log tools, each against a skill naming only the command. Then 5, 6 and 7 through an app's chat | 7, 8 |
| 8 | A repository with no `[gates]` table gives the text, and the other gates keep their default | 9 |
| 9 | The template's starter fails the check as it comes, and passes once filled in | 10 |
| 10 | A session starts with a plugin whose skills have no keys, or an empty one, and `tj selection` names them | 11 |
| 11 | Two writes sent together are both stopped, the text comes once, and both pass when sent again. So does a write in a session that never says a reply is answered, and a write sent again at once. A second push isn't stopped, and one after a compaction is. A skill with only a phrase is back after one. A message that brings 15,000 characters of skills gives them whole, and one queued in a Codex chat brings its own | 12 |
| 12 | One change to one file, new or not, committed or not, asked about through `tj skills for`, `tj hook` and the merge lock, gives one list, with no skill here naming a moment | 13 |
| 13 | Each row of [5.1](#51-when-tj-cant-tell) where `tj` is there to answer, in both clients: what it says names what failed and the way on, and that way works. Where the setting can be read and is `warn` or `off`, no fault stops a step, and none ever stops a message. `tj report` and `tj restart` run while every other step is stopped. A skills file saved by the version before is read | 14 |

---

## 7. Delivery

Each step needs the one before it, and goes to `main` in its own repository.

| # | Step | Passes | State |
| --- | --- | --- | --- |
| 1 | **TJ:** first, prove that text a hook adds to a message reaches the model in Codex in a terminal. Then the `skills` module with the hook and the merge lock on it, the format, its page and its check, the moments, the app's tools and the default. [#703](https://github.com/tjentic/tjentic/issues/703) and [#1056](https://github.com/tjentic/tjentic/issues/1056) change the same files | 1, 3 to 8, 10 to 13 | Built |
| 2 | **`plugin-template`:** `template:new-skill` starts from a starter file holding the keys and the proof, empty. Its own check leaves these keys to `tj skills check`, which its own action, in each publisher's CI, runs through TJ's | 9 | Built |
| 3 | **Each publisher:** every skill gets its keys and proof, and CI runs `tj skills check` from that pull request on | 2, but the count | Built, with step 4 in the same pull request |
| 4 | **Each publisher:** `dev:review` first says to open the skills of what you review. Then the 10 always-on marks go, with `agent:skills` | 2 | Built, `dev` first |

- The template comes before the publishers because its check refuses the new keys today: a scratch skill made from it failed with them, and passed with no key at all.
- To go back, revert the newest step first. An older `tj` ignores the new keys, so `design:preflight` needs its always-on mark back before step 1 goes.

<details>
<summary>Checklist answers</summary>

- **Hook as the last resort** (`tjentic:clients`): in a terminal, only a hook sees a step or a message first. In an app, TJ's relay adds a message's skills from outside, and both ask the same module. The hook's message part, and its run after each reply's steps in Claude, get their own `WORKAROUND` label, to go when both clients tell a program of each first.
- **Crates:** one package, as now. Phrases and text need no crate: text is `str::contains`, and a phrase compares lowercased words.
- **Modules and visibility:** `skills` owns which skills work needs and which an agent has. Its callers use `Selected`, `Work`, `Need` and `Held`, and only it and `Proof` match a `Coverage`, through one function. It knows of no hook, client or gate. `plugins::format` finds what breaks the format, and `cli::skills` only prints.
- **Wiring:** `tj skills check` reads a folder and no account, clock or setting. `tj skills for` reads what the current folder's project selects, as a session's start does.
- **Names:** `skills::Selected`, `skills::Work`, `skills::Need`, `held::Held`, `held::With`, `standards::Moment`, `proof::Proof`.
- **Values:** `Coverage` refuses an empty text or phrase, as it does an empty command. `Moment` is a closed enum.
- **Entities, aggregates, state, events:** none.
- **Ports and storage:** none new. `Held` keeps the hook's own files, in the folders they have today and for the 90 days they have today. The calls stopped once are lines in them.
- **Errors:** `coverage::ParseError` gains one for each key it can refuse. `proof::Mismatch` is `Missed` or `TooWide`. `held::AccessError` is `Read` or `Write`. `plugins::format::Flaw` has one for each thing the check refuses.
- **Panics:** none new.
- **Wire types:** `Metadata` in `plugins::revisions::keys`, and the launch's saved skills, gain the keys.
- **Tests:** unit for matching and proofs, integration through `tj hook` and `tj skills`, native for both clients.
- **Toolchain:** unchanged.

</details>

---

## 8. Open questions

None. A plan in Codex shows at the first file, since nothing shows that its plan mode gives a hook the plan.

Not verified:

- That a hook sees a built-in review its user typed, and the app's own tools in Codex.
- That Claude sends `PostToolBatch` when every step of a reply was stopped. No test shows it, and the five minutes hold if it doesn't.
- A skill that names only commands, and Claude's plan tool, in a client. Only tests without one cover them.
- The publishers' own keys in a live session. Their proofs run in each publisher's checks, and the agent that chose the keys wrote them.

Tested with both clients' own screens and a stand-in model: a skill that names a file, a new file, text, a tool or something the agent is about to do, such as a review, brings its text before the step. One that names a phrase brings it with the message.

Tested by the work on [#884](https://github.com/tjentic/tjentic/issues/884), with a stand-in model, on macOS only: text added to a message reaches the model in Claude, and in Codex through TJ's relay. Claude asks about a server's tool and its plan tool before each runs. With today's rule, the second of two writes sent together goes through.

Sources: TJ at `b51fdded`, the clients' hook documentation ([Claude Code](https://code.claude.com/docs/en/hooks), [Codex](https://learn.chatgpt.com/docs/hooks)) and the publishers' newest skills, read 2 Jan 2027.
