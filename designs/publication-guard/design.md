# Design: the publication guard

| Fact | Value |
| --- | --- |
| Status | Proposed, 6 Dec 2026 |
| Requirements | [Personal details and heated wording never reach a guarded repository](requirements.md) |
| Item | [#443](https://github.com/tjentic/tjentic/issues/443) |
| Builds after | The [Rust-only switch](../rust-only/design.md) ([#330](https://github.com/tjentic/tjentic/issues/330)): `main` is frozen until then, and this design names its modules |
| Yours to decide | [D4](#3-decisions), git's own hook, and [D5](#3-decisions), the clients' hook, which needs a dated exception in the vision |
| Code read | `main` at `1779d11` and the switch's head `dd603e5` ([#431](https://github.com/tjentic/tjentic/pull/431)), 6 Dec 2026 |

### In 30 seconds

- **One guard in `tj`** matches text against your private list and a built-in list of heated wording, and refuses when the destination is guarded. A refusal never repeats the words.
- **It runs in three places:** inside TJ's own writes, in git's pre-push hook, and, if you allow [D5](#3-decisions), in each client's pre-tool hook for the commands agents type.
- **What TJ can reach:** today nothing is checked. TJ's own code can check its own writes, and git's hook every push. Text an agent types into `gh` can be refused only from inside the client, until the drivers of core steps 3 and 6, and then only for subagents.
- **Your list** is a file in a private repository you name, read with your own `gh` and kept on the machine as a copy only you can read.
- **Prior art doesn't fit:** GitHub's custom patterns need a paid product and don't block issue or pull request text; gitleaks and detect-secrets match well but know nothing of destinations or a private list.

---

## 1. The boundary

```mermaid
---
config:
  markdownAutoWrap: false
  flowchart:
    wrappingWidth: 400
---
flowchart TB
    Agent([Agent in Claude Code<br>or Codex]):::outside
    Git[git]:::outside
    subgraph TJ[tj]
        Writes[TJ's own writes:<br>items and reviews]:::inside
        PushCheck[tj guard push]:::inside
        CommandCheck[tj guard command]:::inside
        Guard[The guard]:::inside
        Copy[(Copy of your list)]:::inside
    end
    Private[(Your private list)]:::outside
    Forge[GitHub or<br>Azure DevOps]:::outside

    Agent -->|1 asks for an item<br>or a review| Writes
    Agent -->|2 runs git push| Git
    Git -->|3 pre-push hook:<br>refs and remote| PushCheck
    Agent -->|4 pre-tool hook:<br>each command| CommandCheck
    Writes -->|5 its text| Guard
    PushCheck -->|6 the new commits| Guard
    CommandCheck -->|7 the command's text| Guard
    Guard -->|8 reads| Copy
    Guard -->|9 refreshes the copy| Private
    Guard -->|10 asks who<br>can read it| Forge
    Writes -->|11 cleared text| Forge
    Git -->|12 the push| Forge
    Agent -->|13 gh and az| Forge

    classDef inside fill:#1F6FEB,stroke:#0B3D91,color:#FFFFFF
    classDef outside fill:#F2CC60,stroke:#9A6700,color:#1F2328
```

| # | What moves |
| --- | --- |
| 1 | The agent calls `create_item`, `tj item create` or `tj review`, as today |
| 2, 3 | Git runs its pre-push hook before it sends anything, giving the remote and each ref with its old and new commit |
| 4 | The client runs its pre-tool hook before each shell command ([D5](#3-decisions)) |
| 5–7 | Each caller gives the guard pieces of text and where they are going |
| 8, 9 | The guard reads its copy of your list, and refreshes it from your private repository with your `gh` |
| 10 | The guard asks the forge, with your `gh`, whether the repository is private and who owns it |
| 11–13 | Only cleared text leaves: a refused write, push or command sends nothing, and reviewer text goes with each match masked |

| Inside this change | Outside it |
| --- | --- |
| The guard, the list's format and how TJ reads it, the destination rule, the three places it runs, the `tj guard` commands and the entry TJ writes in your git settings | Old text ([#444](https://github.com/tjentic/tjentic/issues/444)); the `merge` tool, `tj approve` and pin pull requests, which call the guard when their own steps build them; other MCP servers; tone; secrets |

---

## 2. The plan

### 2.1 What the guard matches

| Text | Built-in heated list | Your list | On a match |
| --- | --- | --- | --- |
| **Prose written here:** the messages of commits you committed and the lines they add to Markdown and plain-text files; branch and tag names; titles, descriptions and comments typed in a session or sent by `tj item create` | Yes | Yes | Refused |
| **Everything else in a push:** other lines and paths, other committers' messages, and the names and addresses on a commit or tag | No | Yes | Refused |
| **What TJ's reviewer wrote:** everything in the review's comment, and in the findings it files, that isn't TJ's own wording | Yes | Yes | Masked |

- **Two kinds of text:** a personal detail and heated wording. Your list gives words and patterns for each, so one list serves both (G1).
- **A word** matches whole words and phrases, ignoring case, so a listed word inside a longer one doesn't match. **A pattern** is a regular expression, for anything a word can't say.
- **Why the built-in list stops at prose written here:** code and other people's history hold words it would refuse, and nobody here can reword those. Your own words are caught wherever they land.
- **Why reviewer text is masked:** nobody can reword what a reviewer wrote, so each match becomes `[withheld]` and the rest is sent ([D8](#3-decisions)).
- **"You committed"** means the committer's address is the one git would use in that clone.
- **Your list can let a built-in word through,** which is how a wrong match is fixed ([D6](#3-decisions)).
- **A finding has no place for the matched words.** It holds the kind, the piece of text, the line and the position, so no message, log or report can carry them (G2, G3).

### 2.2 Your list and how TJ reads it

```toml
# The list, in a private repository of yours or a local file.
[personal]
words = ["a word or phrase"]
patterns = ['a regular expression']

[heated]
words = []
patterns = []
allow = ["a built-in word to let through"]
```

```toml
# ~/.config/tjentic/config.toml
[guard]
list = "OWNER/REPO:guard.toml"   # or an absolute path to a local file
own = ["your-account", "your-organisation"]
```

| Rule | Why |
| --- | --- |
| `[guard]` is read from your user file only. In a repository's or a clone's file it is an error. | Nothing a repository commits can switch the guard off or hold the list, as the requirements' constraints ask |
| `own` names the accounts whose private repositories are exempt. It is a setting, not part of the list. | `tj guard status` can show it without printing the list, and it works with no list |
| TJ reads the list through GitHub's contents API with your `gh`, after checking the repository is private. A public one is refused, and so is a local file inside a Git checkout. | G3, in code rather than by care: a file in a checkout can be committed |
| TJ keeps a copy under its cache folder, readable only by you, written atomically. It refreshes at session start, on `tj guard refresh` and when the copy is over a day old. | A push must not wait on the network twice, and an edit to the list takes effect when you ask |
| GitHub out of reach: the copy is used. No copy: publishing is refused. | G5: an old list is still a list, and no list is not |
| The list is parsed strictly, and an error names the line number only | A parser's usual excerpt would print the list |
| No `list`: the built-in list still applies. No `own`: every repository is guarded. | G6, and the guard works for a user with no setup |

### 2.3 Which destinations are guarded

| Destination | Guarded |
| --- | --- |
| A private GitHub repository whose owner is in `own` | No |
| Any other GitHub repository: public, internal, or private under another owner | Yes |
| An Azure DevOps project, or any other host | Yes |
| One TJ can't look up, for any reason | Yes |

TJ asks for the visibility and owner each time it checks, so a repository made public yesterday is guarded today.

### 2.4 Where it runs, and from when

Today nothing is checked. Each row says what can check it, and from which [step](#7-delivery).

| Text | Sent by | Stopped by | From |
| --- | --- | --- | --- |
| Items TJ creates: `tj item create` and `create_item` | TJ | TJ's own code: the guard, before the request is recorded | Step 1 |
| `tj review`'s comment and the findings it files | TJ | TJ's own code: each match is masked before it is sent ([TJ's own writes](#25-tjs-own-writes)) | Step 1 |
| Commit messages, added lines, file paths, the names and addresses on a commit, branch and tag names | `git push`, from any client or shell | Git's contract: its pre-push hook ([pushes](#26-pushes)) | Step 2 |
| Pull request and issue text, comments, reviews and releases typed as `gh` or `az` commands | The agent's shell | Only the client's own pre-tool hook ([commands agents type](#27-commands-agents-type)), if you allow [D5](#3-decisions). No interface of TJ's reaches it. | Step 3 |
| A subagent's commands under TJ's drivers | The client TJ drives | TJ's own interface: its permission answer, where the client asks TJ | Later: core steps 3 and 6 |
| Merge commit text, an approval's text, pin pull requests | The `merge` tool, `tj approve`, core step 4b | TJ's own code | Later: when each is built |

**Not stopped.** The [plan](../../plans/migration/PLAN.md#publication-guard) lists each gap with why it stays and what would close it:

- Text a command line doesn't show: a variable, a script's output, a program such as `curl` that calls the API itself.
- A `gh` or `az` command typed outside a TJ session: in a plain shell, or a plain `claude` or `codex`.
- Git's hook switched off for one push or one clone: `--no-verify`, `-c hook.tjentic.enabled=false`, or the clone's own settings ✔. Typed by you, these are your way out.
- An agent that edits your list or settings, or words a command so the check misses it.
- A command hook that stops part-way through a session, or a Codex hook that fails.
- A forge's own MCP server, such as GitHub's.
- Text typed in a browser, sent from a machine without TJ, or pushed with another, older git.
- A repository made public later.

### 2.5 TJ's own writes

- **An adapter that sends text takes only cleared text.** `guard::Cleared<T>` has a private field, and only the guard builds one, by refusing or by masking, so a new write that skips the guard doesn't compile.
- **An item's draft is cleared before its request is recorded,** so a refused draft leaves no request and its reworded retry is a new one.
- **Reviewer text is masked, never refused ([D8](#3-decisions)).** Every part of the review's comment that isn't TJ's own wording is a piece: each finding's text, place and convention, a dismissal's reason, the gaps and unread paths it reports, and the built-in reviewer's output.
- **A finding the review files is masked the same way,** so filing never stops over a match, and the [review design](../review-gate/design.md#24-the-verdict)'s filing rules and its D19 hold as they are.
- **The verdict doesn't change.** A masked finding keeps its severity and the rest of its words, so the status follows the findings as today.
- **The terminal gets the same cleared comment** when GitHub refuses it. When your list can't be read, the review ends `error` and the terminal gets the refusal, not the comment.
- **This adds one case to the review design's comment,** a masked match. Step 1's pull request records it in that design's change log, or in the review's page under `docs/` once that design is built.

### 2.6 Pushes

- **Git runs the guard.** TJ adds one entry to your user-level git settings: a `pre-push` hook named `tjentic` whose command is the installed `tj guard push`. Git 2.54 added hooks set in configuration ([release notes](https://github.com/git/git/blob/master/Documentation/RelNotes/2.54.0.adoc)).
- **It works beside a repository's own hooks.** On Git 2.56.1 the entry ran before a repository's own `pre-push` script, and with a repository's own `core.hooksPath`; a non-zero exit sent nothing ✔.
- **What it reads.** Git passes the remote and, for each ref, its old and new commit ✔. A deletion publishes nothing, so it is passed unread.
- **Which commits.** Those the new commit reaches and that neither the old one nor any ref the clone holds for that remote reaches. Another remote's refs don't count, so commits already on a private remote are checked on their way to a public one.
- **With no ref for the destination,** a first push or a push to a bare URL ✔, the whole history is checked: publishing history to a new place is publishing it.
- **In each commit:** its message, its author's and committer's name and address, and the lines and paths it adds. For a merge, a line counts as added when no parent has it, which is what resolving a conflict adds ✔.
- **Then the ref:** its name, and an annotated tag's message and tagger. One finding refuses the whole push.
- **TJ keeps the entry in effect.** At every session start it asks git which `pre-push` hooks are in effect in the session's folder (`git hook list pre-push` ✔). It rewrites your user-level entry when it is missing or names another program, and refuses to start in a clone whose own settings switch it off, naming the file.
- **Only an installed `tj` writes the entry,** as the update check already tells one from a development build. Tests and manual runs point `GIT_CONFIG_GLOBAL` at a scratch file ✔, which step 2 adds to the isolation list in `AGENTS.md`.
- **Git 2.54 is required, with or without a list.** An older git ignores the entry, and the built-in list needs it too, so the installer and every session start refuse an older one and name the version.
- **Without `tj`, pushes stop.** An entry whose program is gone refuses every push and names the program ✔, until `git config --global --remove-section hook.tjentic` removes it.

### 2.7 Commands agents type

This section is the plan if you allow [D5](#3-decisions). Its fallback is in that row.

- **The client calls TJ before each command.** Claude Code and Codex both run a `PreToolUse` hook with the tool's name and input, and take exit code 2 with a message as a refusal ([evidence](#3-decisions)).
- **`tj guard command` reads that input.** For a shell command that names `gh` or `az`, it checks the whole command text as prose written here. The usual form, a description in a quoted heredoc, is all on the command line.
- **A plain invocation** is a command that is one `gh` or `az` call, with no shell operator or substitution, so its words can be read with certainty.
- **Exempt only when certain.** A command counts as going to a private repository of yours only when it is a plain invocation whose own `--repo` or `-R` names one. A repository named any other way, in a URL, in the text or on one call of a chain, doesn't count, and the refusal says to name it with `--repo`.
- **A file the command names as its text,** such as `--body-file` or `--input`, is read when the command is a plain invocation and the file exists. Named any other way, the command is refused, since the hook can't tell which file will be sent.
- **A push that switches git's hook off is refused in a session:** `--no-verify`, `-c hook.…`, and a command that changes `hook.tjentic` in any settings file.
- **A hook that never ran is caught at the push.** TJ clears a session's record each time it launches the client, a resume included, and the command hook writes it on its first run. In a TJ session with no record, `tj guard push` refuses and says the command guard isn't running.
- **How a push finds its session:** as `tj handoff` does, from the marker the client sets in what it runs, matched to a session TJ started. A plain `claude` or `codex` is no TJ session, so its pushes are checked by content alone.
- **Delivery.** Claude: in the `--settings` layer TJ already passes at each launch, with `onFailure` set to `block`, so nothing is installed in Claude's profile. Codex: in TJ's own plugin copy, trusted by its hash as the Rust-only build trusts the hooks of the plugins it loads at their pins.
- **It ends where TJ's driver takes over.** When a driver can veto every command of a client itself, that step removes the hook for that client.

### 2.8 What a refusal says

```text
tj: refused: the pull request description holds heated wording on line 4.
Reword it, paraphrasing the decision calmly, and send it again. owner/repo is public.
```

- **Every caller prints the same text and exits non-zero.**
- **A place is named by what it is,** such as "the branch's name" or "the path of a file that commit `1a2b3c4` adds". A path or a name is printed only when it holds no match itself.
- **Nothing passes a refusal.** The guard has no flag, tool or setting for it, and no off switch ([D6](#3-decisions)). The ways round it that stay open are the gaps under [where it runs](#24-where-it-runs-and-from-when).

### 2.9 Commands

| Command | Does |
| --- | --- |
| `tj guard status` | Lists each row of [where it runs](#24-where-it-runs-and-from-when) as guarded or not here, with the reason: the git version, git's entry in this folder, the command hook in this session. Then the list's source, age and number of entries, and the accounts in `own`. Never an entry of the list. |
| `tj guard check --to OWNER/REPO` | Checks text on standard input and exits 0, or 1 with the refusal. For scripts and tests. |
| `tj guard refresh` | Reads the list again now |
| `tj guard push`, `tj guard command` | Run by git and by the clients; not for typing |

---

## 3. Decisions

| # | Decision | Chosen | Rejected, and why | Gives up | State |
| --- | --- | --- | --- | --- | --- |
| D1 | Where the check runs | On the machine, before sending | **GitHub push protection with custom patterns:** see below. **A CI check, or a sweep after publishing:** too late ([#444](https://github.com/tjentic/tjentic/issues/444)). | Text typed in a browser or sent from a machine without TJ | Decided, by the requirements |
| D2 | The matcher | TJ's own, on the `regex` crate | **gitleaks, Betterleaks, detect-secrets:** see below. The matching is one set of expressions; the work is the list, the destinations and the three callers, which no scanner does. | A scanner that others keep up | Decided |
| D3 | Where the list lives | A file in a private repository you name, or a local file outside any checkout, with a private copy in TJ's cache | **In a plugin:** a plugin loads only where a repository selects it. **In a repository's or clone's settings:** committed, or inside a checkout. **The OS credential store:** the list isn't a credential; it stays open if you prefer it. | The network at first use, and a copy on disk that only file permissions protect | Decided. Which repository is yours to name. |
| D4 | Stopping a push | Git's own pre-push hook, set in your user-level git settings | **A TJ `push` tool, with `git push` denied at launch:** Claude's documentation says a Bash rule "isn't a security boundary", and that `git -C . push` gets past `Bash(git push *)`; Codex has no launch rule. **A hook at commit time:** a commit isn't published, and its destination isn't known yet. **`core.hooksPath`:** replaces a repository's own hooks. | Git older than 2.54, and a hook that git lets anyone switch off | **Undecided: Tommy.** The vision says TJ never wraps `git`. A hook is git's own contract, not a wrapper, but it is the first thing TJ registers in git. |
| D5 | Stopping a typed command | The client's own pre-tool hook, for this guard only | **TJ tools for pull requests and comments, with `gh` writes denied at launch** (the fallback): keeps the vision as written, but can't meet done-when 4, since launch rules miss forms, can't tell a `gh api` write from a read, and don't exist for Codex. **Waiting for the drivers:** leaves the path of both incidents open, and Claude's own screen until core step 9. **A read-only sign-in for agents:** a bot identity, which the vision rules out. | The vision's rule against hooks, in one named place, and a dependence on two vendors' hook contracts | **Undecided: Tommy.** It needs a dated exception in the vision. |
| D6 | Getting past a refusal | Rewording only. A wrong match is fixed in your list, and there is no off switch. | **An override flag:** the agent that was refused would use it. **An off switch in your settings:** one line an agent can write. Taking the guard out is installing a build without it. | A quick way past a wrong match | Decided |
| D7 | The built-in heated list | The `rustrict` crate, on prose written here and on reviewer text | **No built-in list:** nothing is caught until a user writes one. **A word list in this repository:** TJ would publish it, and its own push would be refused. | Some ordinary words refused until you allow them, and a crate few others depend on | Undecided: Tommy, with [requirements Q1](requirements.md#6-open-questions) |
| D8 | A match in what the reviewer wrote | Mask the match and send the rest | **Refusing the comment:** the review ends `error` and blocks the merge over text nobody can reword. **Withholding the whole finding:** its author can't learn what it said. **Printing it in the terminal only:** puts the words in an agent's context. | A masked word can make a finding harder to read | Decided |

<details>
<summary>D1: what GitHub's push protection covers, and on which plans</summary>

| Fact | Source |
| --- | --- |
| Custom patterns need GitHub Secret Protection: "Before defining a custom pattern, you must ensure that Secret Protection is enabled on your repository." | [Defining custom patterns](https://docs.github.com/en/code-security/secret-scanning/using-advanced-secret-scanning-and-push-protection-features/custom-patterns/defining-custom-patterns-for-secret-scanning) |
| "You must be on a GitHub Team or GitHub Enterprise plan in order to purchase GitHub Code Security or GitHub Secret Protection." Without it, the feature table shows custom patterns as unavailable for public and private repositories alike. | [About GitHub Advanced Security](https://docs.github.com/en/get-started/learning-about-github/about-github-advanced-security) |
| The organisation is on GitHub Free ✔ | `gh api orgs/tjentic`, 6 Dec 2026 |
| Push protection blocks pushes from the command line, commits made in GitHub's UI, file uploads and requests to the REST API. Its table of surfaces lists no issue, pull request or comment text; secret scanning reads those afterwards, as alerts. | [About push protection](https://docs.github.com/en/code-security/secret-scanning/introduction/about-push-protection), [About secret scanning](https://docs.github.com/en/code-security/secret-scanning/introduction/about-secret-scanning) |
| "By default, anyone with write access to the repository can bypass push protection by specifying a bypass reason." | About push protection |
| Push protection for users is on by default for pushes to public repositories. The pages read don't say it takes custom patterns. | About push protection |

So it would cover pushes only, on a paid plan, with a bypass any writer can use, and it would put the list on GitHub.

</details>

<details>
<summary>D2: the scanners compared</summary>

| | gitleaks | Betterleaks | detect-secrets | `regex` crate |
| --- | --- | --- | --- | --- |
| Latest release | 8.30.1, 21 Mar 2026 | 2.0.0-rc.17, a pre-release | 1.5.0 | 1.13.2, 19 Nov 2026 |
| Maintained | "Gitleaks is feature complete… Future releases will be security patches only"; its author moved to Betterleaks | Yes: a pre-release on 4 Dec, and no stable version 2 yet | The last code change read was Jan 2025 | Yes; 26,271 crates depend on it |
| Your own words and patterns | TOML rules, from a file outside the repository | TOML rules | Needs a Python plugin | Yes |
| Reads | Patches (`git log -p`), folders, standard input. Its README doesn't say commit messages. | The same, with filters that can read a commit message | Files and diffs, not history | Whatever TJ gives it |
| Prints the match | Yes, unless `--redact` | Has `redact` | — | No: TJ's finding can't hold it |
| Runs as | A second program to install and pin on Linux and Windows | The same | Python, which the Rust-only switch removes | Part of `tj` |

Read 6 Dec 2026: [gitleaks](https://github.com/gitleaks/gitleaks), [Betterleaks](https://github.com/betterleaks/betterleaks), [detect-secrets](https://github.com/Yelp/detect-secrets), [regex](https://crates.io/crates/regex).

</details>

<details>
<summary>D5: why the clients' hook, and how it differs from what broke TJ Agents</summary>

**What each client offers for vetoing a command an agent types:**

| Route | Claude Code | Codex |
| --- | --- | --- |
| A rule given at launch | `--disallowedTools`, which TJ uses today. Its documentation: a rule "covers the invocation Claude usually produces and isn't a security boundary around the program". | No documented launch option. Rules are files, "experimental and may change", for commands run outside the sandbox. |
| The pre-tool hook | Gets `tool_input.command`; "blocks the tool even in `bypassPermissions` mode" | Gets `tool_input.command`; exit code 2 blocks. "Non-managed hooks must be reviewed and trusted before they run." |
| TJ's own interface | Headless only: `can_use_tool` is the last of six permission steps, reached when nothing earlier decides or an `ask` rule matches. Claude's own screen has none. | Approval requests reach TJ's driver only for commands the policy sends for approval |

**Checked here, 6 Dec 2026, Claude Code 2.1.337 ✔:** a `PreToolUse` hook passed inline in `--settings` at launch received the command in `bypassPermissions` mode, exit code 2 refused it, and the model was given the hook's message. `onFailure` wasn't run. Codex's hook isn't checked end to end yet: step 3 starts with that spike.

**The four ways TJ Agents' hooks broke, and what is different:**

| It broke on | Here |
| --- | --- |
| Cache cleanup removing the hook's files | Claude's hook is in the settings TJ passes at each launch. Codex's is in TJ's own plugin copy, written again for each build. |
| A client upgrade | The hook's input and its refusal are each vendor's documented contract, and CI runs the real clients at the versions `clients.toml` pins |
| Hook trust | The Rust-only build already reads each hook's hash from Codex and trusts those of TJ's own copies at launch |
| A hook removed without anyone noticing | The push hook, which git runs, refuses after a launch in which the command hook never ran |

**Where it can still fail:** a Claude hook that can't start blocks the command, because TJ sets `onFailure` to `block`. Codex has no such setting: "A `PreToolUse` error, timeout, or malformed response can let the tool run." `tj guard command` answers a refusal for every failure of its own, and the push hook's check catches a hook that never ran since the launch.

**If you say no:** step 3 instead adds TJ tools to open and edit a pull request and to comment, each clearing its text like [TJ's own writes](#25-tjs-own-writes), and denies the usual `gh` write forms at Claude's launch.

Typed commands on Codex then stay open, and so does any form the launch rules miss. Done-when 4 can't be met that way, so the requirements change first and come back to you.

Read 6 Dec 2026: Claude Code's [hooks](https://code.claude.com/docs/en/hooks), [permissions](https://code.claude.com/docs/en/permissions) and [SDK permissions](https://code.claude.com/docs/en/agent-sdk/permissions); Codex's [hooks](https://learn.chatgpt.com/docs/hooks), [rules](https://learn.chatgpt.com/docs/agent-configuration/rules) and [app-server](https://learn.chatgpt.com/docs/app-server).

</details>

---

## 4. What could go wrong

| Risk | What is done |
| --- | --- |
| **The list leaks through TJ itself** | A finding can't hold the matched words. A list error names a line number only. The copy is readable by you alone. A public list repository and a list inside a checkout are refused. Tests use made-up words, and the real list never reaches CI. |
| **A wrong match** | Words match whole words only, and in reviewer text a match costs one masked word. You let a built-in word through in your list and run `tj guard refresh`; with no list, a local file holding only `allow` does it. By hand, `git push --no-verify` is yours to use. |
| **An agent gets round the guard** | Not prevented: the guard stops mistakes. The refusal names no file, the usual ways to switch git's hook off are refused in a session from step 3, and the rest are the gaps under [where it runs](#24-where-it-runs-and-from-when). |
| **The command hook stops running** after a client upgrade or a changed setting | A push after a launch in which it never ran is refused ([commands agents type](#27-commands-agents-type)); `tj guard status` shows it; CI runs both real clients. A session started before step 3's build has no hook, so its pushes are refused until it is restarted. |
| **Git 2.54 becomes a requirement** for every TJ user from step 2 | The installer and session start refuse an older git and name the version, rather than leave pushes unchecked. CI runs the push cases on Ubuntu and Windows with the real git. |
| **`tj` is removed or rolled back** while the entry stays | Every push is refused, naming the program ✔. The rollback removes the entry first, and step 2's revert keeps its removal at session start ([running it](#6-running-it)). |
| **Load on a push** | One lookup of the repository and a scan of the new commits only. `regex` matches in time linear in the text, so no pattern of yours can stall a push. Step 2 measures a push of this repository's whole history and records it. |
| **GitHub out of reach** | The destination counts as guarded and the copy of the list is used. With no copy, publishing is refused (G5). |
| **A failure half way** | A refused push sends no ref. A refused draft records no request. The list's copy is replaced atomically, so a failed refresh leaves the old one. |
| **Other users of your git settings** | Every push from the machine runs the hook, your own and other tools' included. It adds a refusal and changes nothing else. `tj guard status` says it is there. |
| **What depends on it isn't built** | The `merge` tool, `tj approve` and pin pull requests each get an acceptance case in the [plan](../../plans/migration/PLAN.md#publication-guard), so none ships a write that skips the guard. `Cleared` makes that a compile error. |
| **Good data destroyed** | The guard writes only its own copy of the list, its record of each launch's first hook run, and one entry in your git settings, which only an installed `tj` writes. |
| **Nobody is told** | A refusal reaches the agent as the command's error and you through the agent. Nothing is logged, so nothing can leak. |

---

## 5. The tests

Each case is something to observe. Tests use made-up words and a fake forge, so no real list or network is needed.

| # | Case | Tier | Done when |
| --- | --- | --- | --- |
| T1 | The table of [what the guard matches](#21-what-the-guard-matches): both kinds, word and pattern, letter case, a word inside a longer word, each row's lists, and a built-in word let through | Unit, `domain::guard` | 1, 2, 7 |
| T2 | The table of [which destinations are guarded](#23-which-destinations-are-guarded), a failed lookup included | Unit | 3 |
| T3 | For generated text and lists, a refusal's printed form holds no listed word | Unit | 6 |
| T4 | `tj item create` with a listed word: refused, no request recorded, nothing written to the forge. Reworded: created. | Integration | 1 |
| T5 | A `tj review` with a listed word in a finding's text, a dismissal's reason, a gap, the built-in output and a finding to file: the comment and the item are sent with each match masked, the status follows the findings, and the terminal holds no listed word | Integration | 1, 6 |
| T6 | A real `git push` to a bare repository, with the built `tj` as the hook. A listed word in a message, an added line, a line a merge resolves, a path, an author's address, a branch name and a tag message each refuse it, without printing the word, and a repository's own hook still runs. Reworded: it succeeds. | Integration, real git | 2 |
| T7 | That push with a built-in word: refused in your commit's message and in a Markdown line it adds; not in a code line or another committer's message. Then with the forge answering private and yours, and private and another owner's. | Integration, real git | 3, 7 |
| T8 | The list out of reach with a copy, and without one; a list in a public repository; a local list inside a checkout; a list that doesn't parse, whose error holds none of it | Integration | 5 |
| T9 | After each step's cases, a search of output, the log, reports and the database for the test words finds none | Integration | 6 |
| T10 | `tj guard status` before and after setup | Integration | 8 |
| T11 | In each real client at its pinned version, an agent's `gh pr create` and `gh issue comment` with a listed word are refused before anything is written to the forge, in Claude's bypass mode too. So are a command whose only repository of yours is a URL in its text, a chain with `-R` on one call, a `--body-file` after `cd`, and a push with `--no-verify`. | Native CI | 4 |
| T12 | Session start refuses a git that reports a version below 2.54, rewrites a missing entry, and refuses a clone whose settings switch the entry off, naming the file | Integration | 2, 7 |
| T13 | That push when the history already holds a listed word: a first push to a new remote is refused, a push of new commits to a remote that has the old ones succeeds, and deleting a branch with a listed name succeeds | Integration, real git | 2 |
| T14 | In a new session and a resumed one, each launched without the hook, a push is refused, saying the command guard isn't running | Native CI | 4 |

---

## 6. Running it

| | |
| --- | --- |
| Prerequisites | Git 2.54 or newer, which the installer checks. A `gh` signed in to an account that can read the list's repository, or a local list file. |
| Set up | 1. Put the list in a private repository. 2. Add `list` and `own` to `[guard]` in your user settings. 3. Run `tj guard status` and read each row. |
| A machine that can't read your private repository | Point `list` at a local file there, outside any checkout |
| Order | Step 1's build guards TJ's own writes as soon as it is installed. Step 2's build writes the git entry at its first session start. Step 3 needs no setup. |
| A wrong match | Fix it in your list and run `tj guard refresh`. There is no off switch ([D6](#3-decisions)). |
| Roll back | 1. For step 2 or later, remove the entry: `git config --global --remove-section hook.tjentic`. 2. Install the build before the step and revert its pull request. |
| Machines that update themselves | Step 2's revert keeps the entry's removal at session start, since an update doesn't run the installer. Until that machine's next session starts, a push is refused and names the entry. |
| Removing TJ | Remove the entry first: `git config --global --remove-section hook.tjentic` |

---

## 7. Delivery

Each step is one pull request based on `main`, built in order after the Rust-only switch merges.

| Step | Ships | Cases | Needs | State |
| --- | --- | --- | --- | --- |
| 1 | The guard, the list and its reading, destinations, `tj guard status`, `check` and `refresh`, and TJ's own writes. It meets [#443](https://github.com/tjentic/tjentic/issues/443)'s acceptance. | T1–T5, T8–T10 | The switch merged | Not started |
| 2 | Pushes: `tj guard push`, the git entry and the checks at session start, the installer's version check, and `GIT_CONFIG_GLOBAL` in the isolation list of `AGENTS.md` | T6, T7, T9, T12, T13 | Step 1; [D4](#3-decisions) | Not started |
| 3 | Typed commands: `tj guard command`, its delivery to both clients and each launch's hook record | T9, T11, T14 | Step 2; [D5](#3-decisions); the exception's pull request merged | Not started |

- **The exception is its own pull request,** opened once you say yes to D5 and before step 3. It changes `VISION.md` and the first principle in `AGENTS.md` together, and is yours to merge.
- **If you say no to D5,** step 3 builds the fallback instead, after the requirements' done-when 4 changes and you accept that.
- **Docs.** Each step's pull request writes what it shipped into `docs/guard/README.md`, a new page, and updates the [architecture](../../docs/architecture/README.md) and the pages on items, reviews and installing.

---

## 8. Checklist answers

**Rust.** Python's checklist doesn't apply: after the switch `tj` holds no Python.

| Item | Answer |
| --- | --- |
| Crates | The one `tj` package |
| Modules | `domain::guard`: the list, kinds, pieces, findings, cleared text and audiences. `domain::guard::ports`: the two ports. `domain::guard::service`: clearing a draft, a comment, a push and a command. `git`, new: what a push would send, read with git's plumbing, the user-level hook entry and which hooks are in effect. `disk`, new: the local list file, the cached copy and each launch's hook record, in the folders `folders` gives. `github` gains reading a private file and a repository's visibility. `cli::guard`: the commands. `config` gains `[guard]`. `claude` and `codex` gain the hook's delivery in step 3. |
| Visibility | As the crate does today: `pub` only for what the binary and the integration tests call, the rest `pub(crate)` or private |
| Wiring | `main` reads the settings, the cache folder and the clock, builds the adapters and passes them in. The session a push or a command runs in comes from `domain::session::Caller`, as it is. |
| Names | `guard::List`, `Kind`, `Text`, `Piece`, `Finding`, `Refusal`, `Cleared`, `Audience`; the ports `Source` and `Repositories`; no category words |
| Values | `List`, built by `List::parse`, whose invariant is that every pattern compiles and no word is empty (`ListError`). `Piece`: its text, its place, and which `Text` it is, `Prose` or `Content`, which decides whether the built-in list applies. `Cleared<T>`, built only by the service's `clear` and `mask`. `Finding`: kind, piece, line and position, and no text. |
| Entities, aggregates, state, events | None: nothing has identity or a lifecycle, and nothing is stored in the database |
| Behaviour | `List::screen(&self, piece)` and `Audience::guarded(&self)` are inherent methods. `Pieces`, a small trait, gives a draft's, a comment's or a push's pieces. No free function. |
| Ports | `ports::Source`, where the list comes from, with two real implementations: `github` and `disk`. `ports::Repositories`, a repository's visibility and owner, an external boundary. The clock is read in `main` and passed in. |
| Wire and row types | The list's TOML and GitHub's repository answer are `Deserialize` structs in their adapters, converted with `TryFrom`. The clients' hook input is a wire struct in `claude` and `codex`. Domain types derive no serde. |
| Storage | None. The copy of the list and each launch's hook record are files that `disk` owns, so the store's schema doesn't change. |
| Error enums | `ClearError`, `PushError` and `CommandError`, one per use case, each with `Refused(Refusal)` and the list's `ReadError` (`Unreachable`, `Public`, `InCheckout`, `Invalid`) as variants. `mask` fails only with `ReadError`. An audience TJ can't look up is `Audience::Guarded`, not an error. |
| Panics | None |
| Crates compared | Matching: `regex` 1.13.2 (19 Nov 2026; 26,271 dependents), chosen for linear-time matching and `RegexSet`; `aho-corasick` 1.1.5 (772) does words but not patterns, and `regex` already uses it. Built-in list: `rustrict` 0.7.39 (16 Aug 2026; 10 dependents; MIT or Apache-2.0), chosen; `censor` 0.3.0 (Nov 2022; 3) is unmaintained. TOML and command words: `toml` and `shlex`, dependencies of the Rust-only build already. |
| Tests | [Section 5](#5-the-tests): unit tests in `domain::guard`, integration cases in a `guard` module of `tests/it`, with real git and the fake forge |
| Toolchain | No new pin or feature and no `unsafe`. CI needs Git 2.54 or newer on both runners, which step 2 checks and installs where missing. |

**Configuration.** One table, `[guard]`, with two keys, `list` and `own`, in the user file only. Their defaults, unset and empty, are in code and in `docs/guard/README.md`. In another scope the table is refused, naming the file and key.

---

## 9. Open questions

- [ ] **D4: may TJ register git's pre-push hook?** (owner: Tommy) *Recommendation:* yes. Without it no push is guarded. It makes Git 2.54 a requirement of TJ.
- [ ] **D5: may TJ use each client's pre-tool hook for this guard only?** (owner: Tommy) *Recommendation:* yes, as a named exception like the monitor's, ending per client when TJ's driver can veto a command. Its own pull request, for the vision and the principle in `AGENTS.md`, follows your yes.
- [ ] **Which private repository holds your list?** (owner: Tommy) It is named only in your settings, never in a public page.
- [ ] **Requirements [Q1 and Q2](requirements.md#6-open-questions).** (owner: Tommy)
- [ ] **Does `rustrict` refuse ordinary technical prose?** (owner: step 1) It checks this repository's commit messages and issue titles and lists each refusal in its pull request.

---

## 10. Status and change log

- 6 Dec 2026: Proposed. Two reviews of [#458](https://github.com/tjentic/tjentic/pull/458) changed the approach before anyone accepted it; the pull request lists what changed.

Not verified: Codex's hook end to end, and its delivery in TJ's own plugin copy; Claude's `onFailure` set to `block`, read in its documentation and not run; the hook on Claude Code 2.1.332, which `clients.toml` pins, since the check ran on 2.1.337; `rustrict` on technical prose; the time a large push takes; Git for Windows running the hook entry. Code read on 6 Dec 2026.

---

## 11. Glossary

| Word | Meaning |
| --- | --- |
| Audience | Who could read text sent to a destination: guarded, or your own private repository |
| Cleared | Text the guard has passed for one destination |
| Forge | A host of repositories and their trackers: GitHub or Azure DevOps |
| Guarded | A destination where listed text is refused |
| Heated wording | Profane or angry words, from the built-in list and your own |
| Masked | A match in reviewer text replaced by `[withheld]`, with the rest sent |
| Personal detail | A word or pattern you listed as private |
| Plain invocation | A command that is one `gh` or `az` call, with no shell operator or substitution |
| Pre-push hook | A program git runs before it sends a push, which can refuse it |
| Pre-tool hook | A program a client runs before a tool call, which can refuse it |
| Prose written here | Text you or an agent wrote on this machine for people to read: the first row of [what the guard matches](#21-what-the-guard-matches) |

Sources, read 6 Dec 2026: the [requirements](requirements.md); the [vision](../../VISION.md); the [core design](../core.md#38-permission-prompts-in-subagents) and the [review design](../review-gate/design.md); [what already exists](https://github.com/tjentic/tjentic/pull/453); Git's [hooks](https://git-scm.com/docs/githooks#_pre_push) and [2.54.0 release notes](https://github.com/git/git/blob/master/Documentation/RelNotes/2.54.0.adoc); the vendor pages linked in [section 3](#3-decisions); [rustrict](https://crates.io/crates/rustrict). A ✔ marks a fact checked on this machine that day: Git 2.56.1 and Claude Code 2.1.337 in scratch folders.
