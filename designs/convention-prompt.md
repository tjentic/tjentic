# Selected conventions in every Claude session's system prompt

| Fact | Value |
| --- | --- |
| Status | Proposed 5 Dec 2026: Tommy chose this stopgap and approved it as a change to frozen `main`; accepted with its pull request |
| Level | Brief: reverts cleanly and writes no shared data (B1, B3), reaches every managed Claude session (B4), and stage 5a delivers the same format (B2) |
| Item | [#435](https://github.com/tjentic/tjentic/issues/435) |
| Scope | The Python launcher in `src/tjentic`, until the [Rust-only switch](rust-only/design.md#23-starting-a-session)'s stage 5a |
| Code read | `main` at `7407bc5`, 5 Dec 2026 |

### In 30 seconds

- A Claude session `tj` starts or resumes gets every selected convention in its system prompt from the first request.
- The text matches the Rust `Conventions`, so stage 5a sends the same thing.
- It goes through a file, because tjentic's selection is over Linux's limit for one argument.
- Codex gets none until stage 5b, and `tj codex` says so.

## 1. Requirements

- **Problem.** Since the publishers removed their SessionStart hooks on 30 Nov 2026, a convention reaches a session only if the agent opens its skill. On 5 Dec a handoff session skipped `python:domain-design` and broke its rules ([#435](https://github.com/tjentic/tjentic/issues/435)).
- **For.** Anyone who starts Claude with `tj claude` or `tj handoff` in a project that selects plugins.
- **Goals.** Those sessions follow the selected conventions without being asked to load them.
- **Non-goals.** Codex (D3), and starting a handoff in the target repository's worktree (#435's second case, stage 5a).
- **Constraints.** A selection of any size starts: Linux refuses one argument over 128 KiB, and this repository's selection is about 143 KB.
- **Done when:**
  1. A new, resumed or handed-off session's first request holds each selected convention whole, and no task.
  2. The text is composed as step 2c's `Conventions` composes it.
  3. It comes from the installs the launch verified against their pins.
  4. A project that selects nothing launches as before.
  5. `tj codex` in a project that selects plugins prints one line saying it gets none.
- **Open questions.** None.

## 2. Design

- **Format.** `tjentic.plugins.conventions`: each `skills/conventions/<name>/SKILL.md` without frontmatter, trimmed, in `<convention name="plugin:name">` tags, ordered by plugin then name.
- **Reading.** `Installation.conventions` reads the verified install's bytes, so line endings match the Rust reader's. `standards.conventions` replaces the launch's `standards.verify`.
- **Passing.** The text is written to `<state>/tjentic/conventions/<sha256>.md` and passed as `--append-system-prompt-file`. A file is reused only when its bytes match. `--system-prompt-snapshot off` makes a resume take the current selection.
- **Handoff.** The sending `tj handoff` verifies and builds the file; the recipient tab verifies again.
- **Codex.** `tj codex` prints the notice before it opens the terminal.

| Python checklist | Answer |
| --- | --- |
| Distribution, modules, API | Existing `tjentic`; new `plugins.conventions` exporting `Convention`, `Conventions`, `ConventionsError` |
| I/O and direction | No I/O on import; the environment is passed in; `startup` and `standards` depend on `conventions`, which depends only on `errors` |
| Values and behaviour | Frozen `Convention` and `Conventions`, invariants in `__post_init__`; they own composing and writing |
| Adapters | `Installation.conventions` reads plugin files; `Conventions.file` writes TJ's state folder |
| Protocols and dispatch | CI's `Publisher` protocol gains `prompt_rules`, so the native script never checks the host |
| Errors | `ConventionsError` for a name clash or file failure, `StartupError` for an unreadable skill, both from the cause; `None` when nothing is selected |
| Packages | None: the standard library covers hashing and temporary files |
| Everything else | Unchanged; the Rust checklist is unchanged, as no Rust changes, and no other selected plugin has one |

## 3. Decisions

| # | Decision | Why |
| --- | --- | --- |
| D1 | Every selected convention goes in whole, at every launch and resume (about 36k tokens here) | Tommy's choice; smaller selections cost less |
| D2 | A content-addressed file in TJ's state folder, never cleaned up | The handoff builds the arguments in one process and Claude starts in another, so it must outlive the sender; stage 5a replaces this |
| D3 | No Codex text; stage 5b owns it | Codex takes developer instructions only as one `-c` argument, which hits the same limit, and a resumed thread applies new text only at compaction |
| D4 | The handoff verifies plugins in the sender | The conventions must come from verified installs, and the sender builds the arguments |

## 4. Tests

| Done when | Proved by |
| --- | --- |
| 1 | `test_claude.py`: `tj claude` and the handoff recipient pass the file and its text; `test_startup.py`: tasks and stray files left out; CI's native standards job on the installed wheel |
| 2 | `test_conventions.py`: tags, order, trimming, frontmatter and invariants; `test_startup.py`: CRLF kept |
| 3 | `test_claude.py`'s launch cases, which read from the verified installs |
| 4 | `test_claude.py`: no selection, no flag |
| 5 | `test_codex.py`: the notice with a selection, none without |

**By hand.** With the installed `tj`, tjentic and a repository with another selection each show their own conventions in the first request; one that selects nothing shows none.

**Risk.** Each session spends the tokens of D1 before its first turn.
