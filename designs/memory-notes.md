# Memory notes are temporary

| Fact | Value |
| --- | --- |
| Status | Built in [#653](https://github.com/tjentic/tjentic/pull/653), 24 Dec 2026 |
| Level | Brief: one pull request, no change to who may approve, merge or use credentials, and no store schema change |
| Work item | [#645](https://github.com/tjentic/tjentic/issues/645) |
| Decided by Tommy, 24 Dec 2026 | A client's memory stays on, only as a stopgap. Each note names the skill change or work item that replaces it, and goes once that ships. |
| Follows | The [core design](core.md#33-claude-driver)'s drivers and [tools](core.md#37-tjs-tools-and-errors) |

## Requirements

1. A note saved in a TJ session names the GitHub issue or pull request that replaces it, in any repository your own `gh` sign-in can read. One that names none, or one already closed, is refused.
2. When a session starts, a note whose replacement shipped leaves the notes, and TJ says so. Shipped means a merged pull request, or an issue closed as completed.
3. A note that names no replacement, one dropped without shipping, or one TJ can't read stays where it is and is flagged to you and the agent.
4. TJ never deletes a note, and an unreachable GitHub moves none.
5. It works for both clients in any repository, with no plugin and no tracker selected.

## Approach

- **One folder per clone.** Notes live in `tjentic/memory/notes/` in the clone's Git folder, so its worktrees share them and nothing is committed. Outside Git, the folder is under TJ's state folder.
- **Claude reads it, and can't write it.** TJ's `--settings` name it as `autoMemoryDirectory` and deny `Edit` on it, which covers Claude's file tools and the shell commands it recognises. Claude still loads the index, `MEMORY.md`, itself.
- **One tool writes it.** `write_note`, among TJ's tools in both clients, checks the replacement, then writes the note and its index line, from a description of one line and at most 200 characters, where a character a person couldn't see is saved as its code. An earlier version of the note is kept in the archive. TJ's instructions say to use it. Claude runs it without asking, as it does its own memory writes.
- **Codex gets the same notes.** TJ puts the index in Codex's developer instructions, up to 200 lines or 8 KiB, with the folder to read the notes from.
- **A note's text in a client's instructions is data.** The index Codex gets and what the check found, in both clients, are quoted and called data, not instructions, with a character a person couldn't see shown as its code. Each thing found is cut to 300 bytes.
- **The check runs before the client starts,** because that is when the index loads. TJ asks GitHub about every replacement, eight at once, for at most 10 seconds, beginning at another one each start so none is always cut off. A shipped note moves to `tjentic/memory/archive/<date>/` and its index line goes.
- **Existing notes are copied once,** when the clone has no notes folder yet: the Markdown files in Claude's own default folder for the repository, following no link. TJ compares each copy with its original before using it, and leaves the originals alone.
- **No setting moves the copy.** Where your Claude settings name another folder with [`autoMemoryDirectory`](https://code.claude.com/docs/en/memory#storage-location), TJ copies nothing from it and says so once, naming it, so you can move those notes yourself. A setting could name any folder, your home folder included. It copies none either for a repository whose path is so long that Claude shortens it, since another repository could share the shortened name, and says that too.
- **No failure of the notes stops a session.** It starts without what TJ couldn't make or read, TJ says what failed, and Claude is still denied the writes. A copy that failed is tried again at the next start.
- **A folder you don't trust gives no note.** Where Codex doesn't trust it, TJ copies, checks and loads nothing there, and `write_note` saves nothing and says why. Claude starts no session until you trust the folder.

## Decisions

| Decision | Why | Given up |
| --- | --- | --- |
| Deny the client's writes and add a tool | A permission rule matches a path, not a note's text, and Claude's screen offers TJ no other way to approve a write | Claude's own instructions still say to use Write, so a first try can be refused |
| Check at start, with no file watcher | A note only reaches a session through the index loaded at its start | A note written around the rule is flagged at the next start, not at once |
| Save a note when GitHub can't be reached, and say so | Refusing would lose it, and the next start checks it again | Until then it may name an item that is closed |
| Turn off Codex's own memories in TJ sessions (`features.memories=false`) | A background model writes them from whole chats, with no setting to name a replacement or refuse one. **This is the builder's default, not Tommy's decision,** in a commit of its own that can be dropped alone. The [plan](../plans/migration/PLAN.md) records the gap. | Someone who turned them on doesn't get them in TJ sessions |

## What it can't guarantee

- Managed settings outrank TJ's `--settings`: where they name a memory folder, Claude keeps its notes there.
- A script the agent runs can write to the folder, and Codex has no rule that denies it. The next start flags what it finds.
- A closed issue doesn't prove the skill covers the note, so the note is archived and not deleted.
- `claude` started without TJ keeps its own folder: it sees no note TJ saved, and TJ doesn't see what it saves after the copy.
- TJ reads only your own Claude settings for a folder they name, so it says nothing of one that managed settings or a repository's name.
- A replacement in Azure Boards isn't supported yet: name a GitHub issue or pull request.
- A subagent with its own `memory:` folder writes there, outside these notes. Where you turned Claude's memory off, it loads none.

## Tests

| # | Case | Tier |
| --- | --- | --- |
| 1 | In both clients the tool refuses a note with no replacement and one whose replacement closed, and saves a valid one with its index line | `tj mcp` with a stand-in `gh` |
| 2 | Claude's Write, Edit and shell redirect into the folder are refused in `bypassPermissions`, while the index loads and a note can be read | Native, on the pinned Claude |
| 3 | Two worktrees of a clone share notes, and two repositories don't | Launcher with a stand-in client |
| 4 | A note whose replacement shipped in another repository is out of the index when the client starts, and is in the archive | Launcher |
| 5 | A note written by a script, naming no replacement, is flagged at the next start | Launcher |
| 6 | With GitHub unreachable, notes are flagged and none moves | Launcher |
| 7 | All of these hold in a repository with no plugins and no tracker | Launcher |
| 8 | Where the notes can't be made, both clients start and say why, and Claude is denied the writes. Where your Claude settings can't be read, Codex starts without the notes and says why; `tj claude` stops on them, as it does without the notes | Launcher |
| 9 | A folder Codex doesn't trust puts no note's text in its session, and `write_note` saves nothing there | Launcher, and `tj mcp` with a stand-in `gh` |
| 10 | One note that can't be moved is flagged while the others move, and a check cut short reaches every note over its starts | Unit |
| 11 | A settings file naming the home folder copies nothing, and a link or a file that isn't Markdown isn't copied | Launcher and unit |
| 12 | The index and what the check found reach a client quoted, with hidden characters shown | Launcher and unit |

Existing notes are copied and their originals unchanged: launcher. Rust checklist: new modules `domain::note`, `notes` and `github::replacements`, each operation with its own error; no new dependency, and the store is unchanged.
