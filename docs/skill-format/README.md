# Say when a skill loads

A skill is a page of rules for one kind of work, a folder with a `SKILL.md`. TJ gives its text to an agent before that work, whatever the skill is about and whoever publishes it. For that, the skill says when it loads, and proves it with two examples.

**Before you start,** install `tj`, and have a plugin's folder with its manifest, `.claude-plugin/plugin.json`.

## 1. Put the skill in its folder

| Folder in the plugin | Holds |
| --- | --- |
| `skills/conventions/<name>/SKILL.md` | Rules. TJ's [reviews](../workflows/README.md#review-a-pull-request) hold a change to each one |
| `skills/tasks/<name>/SKILL.md` | A procedure an agent follows |

List both folders under `skills` in `.claude-plugin/plugin.json`. TJ reads no skill in a folder that list leaves out, in Claude or Codex. Name the skill as you like: TJ never looks at its name.

## 2. Say when it loads

Write the keys under `metadata` in the frontmatter of `SKILL.md`. This skill covers tests inside Rust source files:

```yaml
---
name: unit-tests
description: Use when writing a unit test in a Rust source file.
metadata:
  covers-text: {"**/*.rs": ["#[test]"]}
  loads-on: {write: src/export.rs, text: "#[test]"}
  not-on: {write: src/export.rs}
---
```

Any one key that matches brings the skill. Each takes one pattern or a list, apart from `covers-text`:

| Key | The skill loads before the agent |
| --- | --- |
| `covers-files: ["docs/**/*.md"]` | Writes a file whose path from its repository's root matches |
| `covers-new-files: ["designs/**/*.md"]` | Writes one the main branch doesn't have yet, where this branch left it |
| `covers-text: {"**/*.rs": ["#[test]"]}` | Adds one of these texts to one of these files. Each text is part of one line |
| `covers-commands: ["gh pr create"]` | Runs a command that starts with these words |
| `covers-tools: ["mail/send_*"]` | Uses a tool, by its server's name and its own |
| `covers-moments: [plan, report]` | Does one of [these things](#moments), however it does it |
| `covers-phrases: ["why did"]` | Starts on a message in which its user typed these words |

- **Files:** `*` stays in one folder and `**` crosses folders. Write one pattern for each choice, since braces aren't read. Reading a file is never covered.
- **Commands:** the program may be in any folder, and options and their values may stand between the words, so `git commit` covers `git -C docs commit -m x`. A word starting with `-` may stand anywhere later, as it is written. Leave out an option's value.
- **Tools:** write them as `server/tool`, whatever each client calls them. A server that a plugin brings goes by its own name.
- **Phrases:** whole words, in any case. Text the user pasted, and a message another agent wrote, aren't searched.

For a skill that every conversation needs from its start, write only `always-on: true`, with no proof. Every agent then reads it, so keep these few.

### Moments

| Moment | What shows it |
| --- | --- |
| `plan` | The first file the agent writes, or a plan it puts to its user in Claude |
| `review` | `gh pr diff`, `codex review` or Claude's own review |
| `findings` | `tj review`, or reading a pull request's or an issue's comments or reviews |
| `failed-check` | `gh pr checks`, `gh run view`, `gh run rerun`, or reading a run's jobs or logs |
| `report` | `git push`, `gh pr create`, `gh pr ready`, `gh pr merge` or `gh issue close` |

A tool of TJ's or of an app that does what a command does counts as that command, for a moment and for `covers-commands`. An example's `use` gives no arguments, so there it counts as the command that the tool does when it's given none.

## 3. Prove it

`loads-on` is a step that must bring the skill, and `not-on` one near it that must not. Each is one of these:

| Example | The agent |
| --- | --- |
| `{write: src/export.rs, text: "#[test]"}` | Writes a file the main branch has. `text`, what it adds, may be left out |
| `{create: designs/export.md}` | Creates a file. It takes `text` too |
| `{run: gh pr create --fill}` | Runs a command |
| `{use: mail/send_message}` | Uses a tool |
| `{say: Why did it stop?}` | Gets this message from its user |

## 4. Check it

```console
$ tj skills check
plugins/acme/skills/conventions/tides/SKILL.md: say when this skill loads, with always-on, covers-files, covers-new-files, covers-text, covers-commands, covers-tools, covers-moments or covers-phrases
plugins/acme/skills/tasks/forecast/SKILL.md: not-on: writing prices.csv brings this skill
2 of 14 skills don't pass
```

- It reads every plugin under the current folder, or under the one you name, with the code a session reads them with. It needs no account and no network.
- It exits with 1 when a skill doesn't pass.
- Run it on the folder of a plugin you only installed for yourself too, since a session doesn't name that plugin's wrong keys.
- Commit what it accepts, then publish the plugin as before.

In your publisher's GitHub Actions, run it after the checkout, pinned at a commit of TJ's `main`. It builds that commit's `tj` once, then keeps it in your repository's cache:

```yaml
- uses: tjentic/tjentic/.github/actions/check-skills@<commit>
```

In a project that selects the plugin, `tj skills for` says which skills a step brings, and what in each:

```console
$ tj skills for write src/export.rs --text '#[test]'
skill            brought by
acme:unit-tests  "#[test]"
acme:rust-style  **/*.rs
```

It takes the words an example takes: `write`, `create`, `run`, `use` or `say`.

## When a skill doesn't arrive

| What you see | Why, and what to do |
| --- | --- |
| The check or `tj selection` says there is no such key or moment | It is misspelled, or your `tj` is older than it. Fix it, or bring `tj` up to date |
| `tj selection` names the skill as one an agent has to open itself | It has no key. TJ gives it only to an agent that opens it |
| The text comes at the commit, not at the write | A script or a program wrote the file, and TJ sees what it holds only then |
| The skill names a text, and an edit beside that text doesn't bring it | Only text the change adds counts. Name the files too, where every edit needs the skill |
| A phrase skill doesn't come | The user worded it another way. Add that wording |

A skill with a wrong key doesn't stop a session, which starts without it and says so. An `always-on` that is neither `true` nor `false` does, since a rule every agent needs would be missing.

[How skills reach an agent](../project-standards/README.md#skills-before-a-step) says what an agent sees at each step, and how a repository sets that.
