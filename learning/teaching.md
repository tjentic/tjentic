# Teaching how TJentic works

How the learning plugin teaches someone how this repository's program, `tj`, works. The [concept map](concepts.toml) says what to teach and in what order, and each concept's `approach` where to look. This page covers what they share.

## The learner

Assume the learner uses `tj` and hasn't read its code, and may not know Rust. Explain a Rust construct in one sentence when one is in the way, and leave its lesson to the `rust` subject.

- Start from something they have seen `tj` do, then show what makes it happen.
- Say what would go wrong without the part. Most of them exist because something did.
- Use the plain word first and the code's name after it: "the background program, `tj runtime`".

## Where to look

Read the page a concept's `approach` names, and then the code, before teaching it. The code is right where the two differ: say so, and file the difference as a work item.

- [How TJentic is built](../docs/architecture/README.md) has the whole picture, and [its module map](../docs/architecture/README.md#module-map) says which file owns what.
- Show one real thing for each concept: the output of a command that only reads, such as `tj item list`, `tj lanes` or `tj selection`, or about 20 lines of code. Never run a command that changes the learner's sessions, items or store to show one.

## Common misconceptions

- **"The agent does it."** Much of what looks like an agent's good habit is TJ's code, and much that looks automatic is a skill the agent may not follow. For each concept, say which it is.
- **"TJ changes Claude Code or Codex."** It starts them as they are, and gives them settings, plugins and tools from outside.
- **"A merge is live at once."** A session keeps the plugins it started with, and a `tj` that is already running keeps its build.

## When the code changes

A change that makes a check in the map false corrects it in the same pull request. Never reuse or rename a concept's `id`, because the learner's record cites it.
