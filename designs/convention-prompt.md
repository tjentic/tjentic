# Selected conventions in every Claude session's system prompt

| Fact | Value |
| --- | --- |
| Status | Proposed. Tommy chose this stopgap on 5 Dec 2026 and approved it as a change to frozen `main`; he accepts this page with its pull request. |
| Level | Brief: it reverts cleanly and writes no shared data (B1, B3), but it reaches every managed Claude session (B4), and the text format is the one stage 5a of the [Rust-only switch](rust-only/design.md#23-starting-a-session) delivers (B2). |
| Item | [#435](https://github.com/tjentic/tjentic/issues/435) |
| Scope | The Python launcher in `src/tjentic`, which starts every session until the switch's stage 5a ships |
| Code read | `main` at `7407bc5`, 5 Dec 2026 |

## 1. Requirements

Since 30 Nov 2026, when the publishers removed their SessionStart hooks, no session gets a selected convention unless the agent opens its skill. On 5 Dec 2026 a handoff session skipped `python:domain-design` and modelled records the convention rules out ([#435](https://github.com/tjentic/tjentic/issues/435)).

1. A Claude session that `tj` starts or resumes, from `tj claude` or `tj handoff`, in a repository that selects plugins has the text of every selected plugin's conventions in its system prompt from its first request, with no skill invocation.
2. The text is composed as step 2c's `Conventions` composes it, so stage 5a's Rust launcher sends the same text: each convention's `SKILL.md` after its frontmatter, trimmed, inside `<convention name="plugin:name">` tags, ordered by plugin and then name, with a blank line between. Tasks are never included.
3. The conventions come from the plugin installs the launch already verified against their pins, so a session never sees a convention its skills don't match.
4. A repository that selects no plugins launches exactly as before.
5. A selection of any size starts: Linux refuses a single argument over 128 KiB, and this repository's selection is about 150 KB.

Out of scope: starting a handoff in the target repository's worktree ([#435](https://github.com/tjentic/tjentic/issues/435) case 2, stage 5a), and Codex (D3).

## 2. Design

- **Types.** A new module `tjentic.plugins.conventions` owns the format, as two frozen values. `Convention` holds a plugin, a name and a text; its invariant, checked in `__post_init__`, is that plugin and name can sit in the tag (non-empty, no whitespace, `"`, `<`, `>` or `:`). Its named constructor `from_skill` drops the frontmatter by the same rule as `tj/src/revisions.rs`'s `Skill::text`, and its `__str__` is its tag block. `Conventions` holds them ordered by plugin and then name, each named once, checked in `__post_init__`; `Conventions.collect` sorts any number and raises `ConventionsError`, a `TjenticError`, when two selected plugins share a name and a convention. Its `__str__` is the text, a blank line between blocks, and `file(folder)` writes it (below).
- **Reading.** `Installation.conventions(plugin)`, beside `hook_handlers`, reads each `skills/conventions/<name>/SKILL.md` under the verified install's root, as `Tree::conventions` does: an entry without a `SKILL.md` is skipped, and a file that can't be read or decoded, or a folder name that can't name a convention, raises `StartupError` from the cause.
- **The selection.** `standards.conventions(host, directory, environment)` collects the conventions of `standards.verified`'s installs, replacing the launch's `standards.verify` call, so the check runs once.
- **Passing it to Claude.** `Conventions.file` puts the text in a file named by its SHA-256 under TJ's state folder, `~/.local/state/tjentic/conventions/`, written once through a temporary file and a rename, and never deleted (D2). `sessions.claude.arguments` adds `--append-system-prompt-file=<path>` after the existing `--append-system-prompt` hint when there is text, and nothing when there is none. `--system-prompt-snapshot off`, already passed, makes a resumed session render the current selection's text rather than its first launch's.
- **Both launch paths.** `tj claude` (`sessions.claude.launch`) and the handoff recipient (`hosts.claude.terminal.recipient`) build the file from the launch directory. The recipient now verifies the selection in the sending `tj handoff`, so a stale plugin fails the handoff before a tab opens; the recipient tab still verifies again.
- **Tests.** `tests/test_conventions.py`: the frontmatter cases of the Rust tests, ordering and tags, both invariants, and the file written once and reused. `tests/test_startup.py`: tasks and stray files ignored, and unreadable skills refused. `tests/test_claude.py`: `tj claude` and the handoff recipient pass the file and its text, and a project without a selection passes no flag.
- **CI.** The native-standards job already starts the installed wheel's `tj claude` against the pinned Claude, captures the first request, and requires each publisher rule once in the project and never in the control or the unrelated fixture projects. Each host's `scripts/native_hosts/<host>/publisher.py`, which the script already selects by host, gains `prompt_rules`, the texts `tj` puts in that client's prompt itself: each convention's block for Claude, none yet for Codex. The script adds them to the rules without comparing the host.

## 3. Decisions

| # | Decision | Why |
| --- | --- | --- |
| D1 | Every selected convention goes in, whole, at every launch and resume: about 150 KB, some 37k tokens, for this repository | Tommy's choice. Smaller selections cost proportionally less. |
| D2 | A content-addressed file in TJ's state folder that is never cleaned up, rather than a temporary file | The handoff builds the arguments in one process and Claude starts in another tab, so the file must outlive the sender. Each distinct selection revision adds one file of about the selection's size; stage 5a replaces this. |
| D3 | No Codex change | Not cheap: Codex takes developer instructions only as one `-c` argument, which hits the same 128 KiB cap, and a resumed Codex thread applies new developer text only at compaction (plan, current checkpoint). Stage 5a's Codex launch owns it. |
| D4 | The handoff verifies plugins in the sender | The conventions must come from verified installs, and the sender builds the arguments. |

## 4. Verification

With the installed `tj`, start a session in tjentic (selects `python`, `rust` and others), in a second repository with a different selection, and in a repository that selects nothing. Each of the first two shows its own selection's conventions in the first request's system prompt, `python:domain-design` among tjentic's; the control shows none.
