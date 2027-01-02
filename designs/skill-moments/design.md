# Design: every skill arrives when it's needed

| Fact | Value |
| --- | --- |
| Status | Proposed, 2 Jan 2027. Tommy accepts [section 1](#1-how-a-skill-arrives), with the requirements |
| Requirements | [The requirements](requirements.md) |
| Item | [#1058](https://github.com/tjentic/tjentic/issues/1058) |
| Builds on | The gate before a step ([#815](https://github.com/tjentic/tjentic/pull/815)), and skills given back after a compaction ([#1063](https://github.com/tjentic/tjentic/pull/1063)) |
| Scope | TJ's hook and its reader of skills here, the publishing check in `plugin-template`, then the skills themselves |

### In 30 seconds

- TJ's **hook** is the small part of TJ that Claude and Codex run before each step an agent takes. It already stops a step once to give the agent a skill's text.
- A **moment** is a name for something an agent can do in several ways. A skill names the moment, and TJ alone knows the ways, in each client and app.
- The hook also starts to run when a message reaches the agent, to look for the phrases a skill names.
- Nothing else is new: no model chooses, and nothing runs at the end of a turn.

---

## 1. How a skill arrives

```mermaid
sequenceDiagram
    participant S as Sam, who<br/>develops TJentic
    participant C as The client, Claude or Codex,<br/>running Sam's agent
    participant H as TJ's hook
    S->>C: Writes "Why did exports lose rows?"
    C->>H: Shows the message before the agent reads it
    H-->>C: Adds the text of tjentic:mistakes, which names the phrase "why did"
    C->>H: Asks before the agent writes src/export.rs, its first file
    H-->>C: Stops the write once, with the text of design:levels, which names the moment plan
    C->>H: Asks again, and the write goes through
    C->>H: Asks before the agent merges with the app's own merge tool
    H-->>C: Stops it once, with dev:delivery, which names report, and dev:pull-requests, which names gh pr merge
```

### 1.1 What shows each moment

| Moment | In both clients | Besides |
| --- | --- | --- |
| `plan` | The first file it writes in a repository | Claude: it puts a plan to its user in plan mode |
| `review` | `codex review` | Claude: it opens its built-in review |
| `findings` | `tj review`; `gh pr view --comments` | The app's tool that reads a pull request |
| `failed-check` | `gh run view`, `gh run rerun` | The app's tools for a check's log and rerun |
| `report` | `git push`; `gh pr create`, `ready` or `merge`; `gh issue close` | The app's tools for the same |

An agent that already has a skill isn't given it again until its conversation compacts.

### 1.2 Key code

```text
src/
├── domain/standards/moment.rs    # new: the moments, and the commands that show each
├── domain/standards/coverage.rs  # changed: a skill's new files, moments and phrases
├── domain/standards/step.rs      # changed: which files a step creates, and what else shows a moment
├── plugins/revisions.rs          # changed: reads the three new keys
├── agents/hook.rs                # changed: answers a message, and takes more tools
├── agents/claude.rs, codex/      # changed: run the hook on messages and on those tools
├── app/t3code.rs                 # changed: which command each of the app's own tools stands for
└── gates/skills/unread.rs        # changed: `refuse` is the default
```

```rust
// domain/standards/moment.rs
/// Something an agent does that no one file or command shows, by the name a skill gives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Display, EnumString)]
#[strum(serialize_all = "kebab-case")]
pub enum Moment { Plan, Review, Findings, FailedCheck, Report }

impl Moment {
    /// Whether `step` is this moment.
    pub fn is(self, step: &Step) -> bool { … }
}

// domain/standards/coverage.rs
pub struct Coverage {
    files: PathPatterns,
    new_files: PathPatterns,
    commands: Vec<CommandPattern>,
    moments: Vec<Moment>,
    phrases: Vec<Phrase>,
}

/// Words a skill waits for in a user's message: whole words, in any case.
pub struct Phrase(String);

impl Coverage {
    /// What of `step` it covers, as its author wrote it. Empty when it covers none of it.
    pub fn covered<'a>(&'a self, step: &'a Step) -> Vec<&'a str> { … }
    /// The phrases `message` holds.
    pub fn heard<'a>(&'a self, message: &str) -> Vec<&'a str> { … }
}

// agents/hook.rs
/// What a tool other than a shell or an editor counts as.
pub enum Stands {
    /// The command it does the work of, such as `gh pr merge` for an app's merge tool.
    Command(&'static [&'static str]),
    /// A moment nothing else shows, such as Claude putting a plan to its user.
    Moment(Moment),
}
```

- A moment TJ doesn't know gives nothing and shows in `tj report`, since a publisher may be ahead of an installed `tj`. The publishing check is what refuses a misspelt one.

### 1.3 Decisions

| Decision | Status | Why | What it affects |
| --- | --- | --- | --- |
| A skill names a moment, and TJ holds the list | Proposed | One word works in both clients and in an app, and TJ changes the ways without touching a skill | Publishers: a new moment needs a TJ release |
| The report rules arrive before the agent first pushes, merges or closes something, not when it stops talking | Undecided: recommended | At the end of a turn you'd see the wrong report first, then a second one | An answer with nothing pushed or merged gets them only if it wrote a file, through `plan` |
| Phrases in your messages load skills | Undecided: recommended | Nothing else shows a complaint or a wish to learn. A first list of phrases about mistakes matched 21 of 325 typed messages | A phrase can match by chance, which costs only the text |
| A session's start isn't a moment | Undecided: recommended | Always-on already does exactly that | None: no skill needs it |
| `refuse` becomes the default of `[gates.skills.unread]` | Undecided: recommended | At `warn` TJ only names the skill, and nine publishers are on it | Every repository: each skill stops one step, once. A repository can still set `warn` or `off` |
| 10 of 15 always-on skills stop being so | Undecided: recommended, after the rest works | Their files, commands and moments bring them: 7,109 words at the start become 2,984 | [Which](#3-what-each-skill-names). Without TJ's hook they load by description alone |

---

## 2. Worked example

1. **Sam writes "Why did exports lose rows?"**
   - The message holds `why did`, so the agent reads `tjentic:mistakes` with it.
2. **The agent finds the cause and writes `src/export.rs`.**
   - It is the agent's first file, so the write is `plan`. It is also Rust, so the Rust skills that name `**/*.rs` come in the same stop.
   - The agent states the change's level, as `design:levels` asks, and writes the file.
3. **It runs the tests, commits and pushes.** `dev:delivery` came at the first file, so the push isn't stopped for it.
4. **The conversation compacts, and the agent merges with the app's tool.**
   - The tool counts as `gh pr merge`, which is `report`, so `dev:delivery` comes back before the merge.
   - Its report to Sam opens with what was before and what is now.

---

## 3. What each skill names

The 18 that name nothing today. Each publisher settles its own words when it builds this.

| Skill | Names |
| --- | --- |
| `design:levels`, `personal:replacements` | `plan` |
| `design:write`, `rust:design-checklist` | New files: `designs/**/*.md` |
| `dev:delivery` | `plan`, `report` |
| `rust:code-excerpts` | `report` |
| `design:review`, `documentation:review` | `review` |
| `dev:respond-comments` | `findings` |
| `learning:explain`, `learning:quiz` | Phrases, such as "teach me" and "quiz me" |
| `tjentic:mistakes`, `tjentic:legacy` | Phrases, such as "why did" and "TJ Agents" |
| `dev:adopting-conventions` | New files: a skill. Phrases, such as "from now on" |
| `template:new-plugin`, `template:naming` | New files: a plugin's manifest, and a skill for the second |
| `dev:logging` | Code files: 191 words |
| `dev:refactors` | `tj item create`, where a refactor is put off |

Others gain one: `agent:solution-assessment` and `personal:delivery` name `plan`, `dev:verification` names `failed-check`, and `tjentic:decisions` names `findings`. `agent:naming`, `documentation:document-kinds` and `template:new-skill` name new files.

| Always on today | After |
| --- | --- |
| `personal:approval`, `personal:defects`, `agent:mistakes`, `tjentic:overview`, `tjentic:concepts` | Stay: they shape what is said before any step |
| `design:preflight` | `plan` |
| `dev:modelling`, `dev:workarounds`, and `code-style`, `naming`, `domain-design` and `error-handling` of `rust` | Code files |
| `github:authority` | The commands that write to GitHub |
| `agent:lanes` | `tj lane`, `tj handoff` and `tj fork`, where TJ already gives its text |
| `agent:skills` | Dropped: once every skill arrives by itself, it has nothing to say |

---

## 4. Options

<details>
<summary>How can a skill say "when planning"?</summary>

| Option | For | Against | Decision |
| --- | --- | --- | --- |
| It names a moment that TJ knows | One word, both clients, any app. The check can refuse a misspelling | TJ must release a new moment | Chosen |
| It lists every command and tool | Nothing new in TJ | Each skill repeats the same list, and misses what an app adds, as `gh pr merge` does today | Rejected |
| It names the client's own events | No list in TJ | Written twice, and breaks when a client changes | Rejected |
| The repository maps moments to skills | It already does for `[review]` and `[lanes]` | Every repository repeats what the publisher knows | Rejected |
| A small model picks skills for each message | Covers anything a description says | Costs each message time and money, and is wrong sometimes with no reason to show | Rejected |
| Every skill is always on | Nothing is missed | About 43,000 words in every conversation | Rejected |

</details>

<details>
<summary>When do the report rules arrive?</summary>

| Option | What you see | Decision |
| --- | --- | --- |
| Before the first step that finishes something, and at the first file | One report, in the right shape | Chosen |
| When the agent stops, if it doesn't have them | The wrong report, then a second | Rejected |
| With your first message | One report | Rejected: every question would carry them |

</details>

<details>
<summary>Why not a pattern on the text being written, such as a log line?</summary>

It would load `dev:logging` only when a log line is written. Only that skill and a few that load slightly too often would gain, and a command's text is hard to read reliably. Left out until a count shows it is worth it.

</details>

---

## 5. What could go wrong

| Risk | What is done |
| --- | --- |
| Many skills arrive at the first file: about 3,700 words for `plan`, and the file's own | They come in one stop. It is less than the 4,125 words that leave every conversation's start |
| A new default surprises a repository | The refusal says what to do, and the same call then goes through. The release note names the setting |
| The hook fails or is slow on a message | The message goes on without the text, as a call does, and `tj report` has the reason |
| Claude cuts what a hook adds at 10,000 characters | A message's skills go in parts, as [#1063](https://github.com/tjentic/tjentic/pull/1063) gives them after a compaction |
| A phrase matches a pasted log | The text is added once for the conversation, and nothing is stopped |
| An always-on mark goes before TJ is ready | It is the last step, after the new `tj` is out and the new keys are in use |
| [#1056](https://github.com/tjentic/tjentic/issues/1056) asks a file's skills for a record | Only skills that name files or new files count. A moment or a phrase leaves nothing in a pull request |

---

## 6. Tests

| # | Case | [Done when](requirements.md#4-done-when) |
| --- | --- | --- |
| 1 | The publishing check fails on a skill with no key, and on `covers-moments: [planning]` | 1, 8 |
| 2 | For each moment, a native case in each client takes the step without having opened the skill, and finds its last line in the next request. It fails with the moment removed | 2 |
| 3 | `designs/new.md` is created, then edited in a new conversation: the first is stopped, the second isn't | 3 |
| 4 | A message with the phrase, and the same one without it | 4 |
| 5 | The app's merge, create and log tools, each against a skill naming only the command | 5 |
| 6 | 2, 4 and 5 through an app's chat as well as a terminal | 6 |
| 7 | A repository with no `[gates]` table gives the text | 7 |
| 8 | A second push is not stopped, one after a compaction is, and a hook that fails lets both through | 9 |

---

## 7. Delivery

Each is one pull request to `main` in its own repository. Step 1 passes tests 2 to 8, and steps 2 and 4 pass test 1.

| # | Step | State |
| --- | --- | --- |
| 1 | **TJ:** first, prove that text added to a message reaches the model in both clients. Then the keys, the moments, the app's tools, the default and the docs. Starts after [#703](https://github.com/tjentic/tjentic/issues/703), which changes the same files | Waits for acceptance |
| 2 | **`plugin-template`:** the check accepts the new keys | Needs 1 |
| 3 | **Each publisher:** its skills name their moments, new files and phrases | Needs 2 |
| 4 | **`plugin-template`:** the check refuses a skill that names nothing | Needs 3 |
| 5 | **Each publisher:** the 10 always-on marks go | Needs 3 |

To go back, revert the step. A `tj` from before step 1 ignores the new keys.

<details>
<summary>Checklist answers</summary>

- **Hook as the last resort** (`tjentic:clients`): only a hook sees a step before it runs, and a message before the agent does, in a terminal. It is the hook that ships with `tj` today, on one more event, under its existing `WORKAROUND` label.
- **Crates, toolchain, storage, entities, events:** unchanged.
- **Modules and visibility:** `domain::standards::moment` is new, and `pub` like its siblings. Everything else extends a module that owns the subject.
- **Domain types:** `Moment` is a closed enum. `Phrase` refuses an empty text when it is built, as `CommandPattern` does.
- **Errors:** `coverage::ParseError` gains `Phrase`. An unknown moment is reported, not refused.
- **Wire types:** `Metadata` in `plugins::revisions`, and the launch's saved skills, each gain the three keys.
- **Tests:** unit for what a step or message matches, integration through `tj hook`, native for both clients.

</details>

---

## 8. Open questions

- [ ] The five decisions marked undecided in [1.3](#13-decisions) (owner: Tommy)
- [ ] Whether Codex's plan mode shows a plan to a hook. Until it's known, a Codex plan shows at the first file (owner: whoever builds step 1)

Not verified: that text added to a message reaches the model. It is read from each client's documentation, and step 1 starts by proving it. The app's tools were seen in saved conversations, and Claude's plan tool in its list of tools, but neither in front of a hook.

Sources: TJ at `916397d2`, [#1063](https://github.com/tjentic/tjentic/pull/1063), the clients' hook documentation ([Claude Code](https://code.claude.com/docs/en/hooks), [Codex](https://learn.chatgpt.com/docs/hooks)) and the publishers' newest skills, read 2 Jan 2027.
