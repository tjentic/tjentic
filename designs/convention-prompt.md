# Selected conventions in every Claude session's system prompt

| Fact | Value |
| --- | --- |
| Status | Proposed 5 Dec 2026, a stopgap Tommy chose as a change to frozen `main` |
| Level | Brief: reverts cleanly (B1, B3), reaches every managed Claude session (B4), shares stage 5a's format (B2) |
| Item | [#435](https://github.com/tjentic/tjentic/issues/435) |
| Scope | The Python launcher, until [stage 5a](rust-only/design.md#23-starting-a-session); code read at `7407bc5`, 5 Dec 2026 |

### In 30 seconds

- A Claude session `tj` starts or resumes gets every selected convention in its system prompt.
- The text matches the Rust `Conventions` and goes through a file.
- Codex gets none until [stage 5b](rust-only/design.md#6-delivery), and `tj` says so.

---

## 1. Requirements

- **Problem.** A convention reaches a session only if the agent opens its skill, so a handoff broke `python:domain-design` ([#435](https://github.com/tjentic/tjentic/issues/435)).
- **For, goal.** Whoever uses `tj claude` or `tj handoff`: sessions have the rules without asking.
- **Not.** Codex, the target repository's worktree ([stage 6a](rust-only/design.md#6-delivery)), or unlisted plugin dependencies.
- **Constraint.** The selection here, about 143 KB, passes Linux's 128 KiB limit on one argument.
- **Done when:** (1) the first request of a new, resumed or handed-off session holds each selected convention whole and no task; (2) composed as [step 2c](core.md#step-2c-conventions) composes it; (3) from verified installs; (4) no selection, no change; (5) `tj` says a Codex session gets none.
- **Open questions.** None.

---

## 2. Design

- `plugins.conventions` composes each `SKILL.md`, without frontmatter and trimmed, into `<convention name="plugin:name">` tags, ordered by plugin then name.
- `standards.conventions` reads the installs it verifies, undoing a CRLF checkout.
- The text goes to `<state>/tjentic/conventions/<sha256>.md`, reused only on matching bytes, then to `--append-system-prompt-file`. A resume rebuilds it.
- The sending `tj handoff` verifies and writes it; the recipient tab verifies again.

Python checklist:

- **Structure:** existing distribution; new `plugins.conventions` exports `Convention`, `Conventions`, `ConventionsError`, and depends only on `errors`; no I/O on import.
- **Types and boundaries:** frozen values check their invariants; `Installation` reads plugins, `Conventions.file` writes state; CI's `Publisher` protocol gains `prompt_rules`.
- **Errors:** `ConventionsError` and `StartupError`, from the cause; `None` for no selection.
- **Packages:** none. `python-frontmatter` 1.3.0 parses YAML and adds PyYAML; this needs only the Rust reader's exact line split.
- Everything else is unchanged, including the Rust checklist.

---

## 3. Decisions

| Decision | Why |
| --- | --- |
| D1: every convention whole, at each launch (about 36k tokens here) | Tommy's choice |
| D2: a content-named file, never deleted | It must outlive the sending process |
| D3: no Codex text before [stage 5b](rust-only/design.md#6-delivery) | One `-c` argument has the same limit |
| D4: the sender verifies a handoff's plugins | It builds the arguments |

---

## 4. Tests

- 1, 3: `test_claude.py`, `test_startup.py` and CI's native jobs. 2: `test_conventions.py`, `test_startup.py`.
- 4: `test_claude.py`. 5: `test_codex.py`.
