# Design: the publication guard

| Fact | Value |
| --- | --- |
| Status | Proposed, 16 Dec 2026 |
| Requirements | [Personal details and heated wording never reach a guarded repository](requirements.md) |
| Item | [#443](https://github.com/tjentic/tjentic/issues/443) |
| Yours to decide | [D4](#4-decisions), git's own pre-push hook, and [D5](#4-decisions), the clients' pre-tool hook, which needs a dated exception in the vision |

### In 30 seconds

- **One check in `tj`, the guard,** matches outgoing text against your private list and a built-in list of heated wording. It refuses the text when the destination is guarded, and never repeats the matched words.
- **It runs in three places:** in TJ's own writes, in git's pre-push hook ([D4](#4-decisions)) and, if you allow [D5](#4-decisions), in each client's pre-tool hook for the `gh` and `az` commands agents type.
- **Your list** is a file in a private repository you name, read with your own `gh` and copied to the machine where only you can read it.
- **The only way past a refusal is to reword.** There is no override flag and no off switch.

---

## 1. How text is checked

```mermaid
---
config:
  markdownAutoWrap: false
  flowchart:
    wrappingWidth: 400
---
flowchart TB
    agent(["Agent in Claude Code or Codex"]):::outside
    subgraph boundary["tj"]
        writes["TJ's own writes"]:::inside
        pushcheck["tj guard push"]:::inside
        commandcheck["tj guard command"]:::inside
        guard["The guard"]:::inside
        copy[("Copy of your list")]:::inside
    end
    git["git"]:::outside
    list[("Your private list")]:::outside
    forge["GitHub or Azure DevOps"]:::outside

    agent -->|"1 asks for an<br>item or a review"| writes
    git -->|"2 pre-push hook"| pushcheck
    agent -->|"3 pre-tool hook"| commandcheck
    writes -->|"4 text and<br>where it goes"| guard
    pushcheck -->|"5 the new commits"| guard
    commandcheck -->|"6 the command's text"| guard
    guard -->|"7 reads"| copy
    guard -->|"8 refreshes the copy"| list
    guard -->|"9 asks who<br>can read it"| forge
    writes -->|"10 cleared text only"| forge

    classDef inside fill:#1F6FEB,stroke:#0B3D91,color:#FFFFFF
    classDef outside fill:#F2CC60,stroke:#9A6700,color:#1F2328
```

| # | What moves |
| --- | --- |
| 1 | The agent calls create\_item, tj item create or tj review, as today |
| 2 | Before git sends a push, it runs its pre-push hook with the remote and each ref |
| 3 | Before each shell command, the client runs its pre-tool hook (D5) |
| 4 | Each caller gives the guard pieces of text and their destination |
| 5 | The push check gives the commits the push would publish |
| 6 | The command check gives a gh or az command's text |
| 7 | The guard reads its copy of your list |
| 8 | It refreshes the copy from your private repository with your gh |
| 9 | It asks the forge whether the destination is private and who owns it |
| 10 | Only cleared text leaves; a refused write, push or command sends nothing |

<details>
<summary>Diagram spec</summary>

```toml
kind = "boundary"
name = "tj"
inside.writes = { name = "TJ's own writes" }
inside.pushcheck = { name = "tj guard push" }
inside.commandcheck = { name = "tj guard command" }
inside.guard = { name = "The guard" }
inside.copy = { name = "Copy of your list", kind = "store" }
outside.agent = { name = "Agent in Claude Code or Codex", kind = "person" }
outside.git = { name = "git" }
outside.list = { name = "Your private list", kind = "store" }
outside.forge = { name = "GitHub or Azure DevOps" }
moves = [
    { source = "agent", target = "writes", what = "asks for an item or a review", detail = "The agent calls create_item, tj item create or tj review, as today" },
    { source = "git", target = "pushcheck", what = "pre-push hook", detail = "Before git sends a push, it runs its pre-push hook with the remote and each ref" },
    { source = "agent", target = "commandcheck", what = "pre-tool hook", detail = "Before each shell command, the client runs its pre-tool hook (D5)" },
    { source = "writes", target = "guard", what = "text and where it goes", detail = "Each caller gives the guard pieces of text and their destination" },
    { source = "pushcheck", target = "guard", what = "the new commits", detail = "The push check gives the commits the push would publish" },
    { source = "commandcheck", target = "guard", what = "the command's text", detail = "The command check gives a gh or az command's text" },
    { source = "guard", target = "copy", what = "reads", detail = "The guard reads its copy of your list" },
    { source = "guard", target = "list", what = "refreshes the copy", detail = "It refreshes the copy from your private repository with your gh" },
    { source = "guard", target = "forge", what = "asks who can read it", detail = "It asks the forge whether the destination is private and who owns it" },
    { source = "writes", target = "forge", what = "cleared text only", detail = "Only cleared text leaves; a refused write, push or command sends nothing" },
]
```

</details>

| Inside this change | Outside it |
| --- | --- |
| The guard, the list's format and how TJ reads it, which destinations are guarded, the three places it runs, the `tj guard` commands and the one entry TJ writes in your git settings | Text already published ([#444](https://github.com/tjentic/tjentic/issues/444)); writes TJ builds later, which call the guard when they are built; other MCP servers; tone; secrets |

---

## 2. A worked example

1. **An agent opens a pull request in a public repository** with `gh pr create`, and its description repeats a heated word from your message.
   - The client runs its pre-tool hook, and `tj guard command` refuses the command before anything is sent.
   - The agent sees: `tj: refused: the pull request description holds heated wording on line 4. Reword it, paraphrasing the decision calmly, and send it again. owner/repo is public.`
2. **The agent rewords the description** and runs the command again. It goes through.
3. **The agent pushes a commit** whose message names a detail from your list.
   - Git runs its pre-push hook, `tj guard push` finds the detail in the new commit's message, and no ref is sent.
   - The refusal names "the message of commit `1a2b3c4`", never the detail.
4. **The same push to a private repository of an account you named as yours** goes through: your own private repositories are not guarded.

---

## 3. The plan

### 3.1 What the guard matches

| Text | Built-in heated list | Your list | On a match |
| --- | --- | --- | --- |
| **Prose written here:** messages of commits you committed and the lines they add to Markdown and plain-text files; branch and tag names; titles, descriptions and comments typed in a session or sent by `tj item create` | Yes | Yes | Refused |
| **The rest of a push:** other lines and paths, other committers' messages, the names and addresses on a commit or tag | No | Yes | Refused |
| **What TJ's reviewer wrote:** the review's comment and the findings it files, apart from TJ's own wording | Yes | Yes | Masked |

- **Your list gives words and patterns for each kind,** a personal detail or heated wording. A word matches whole words and phrases, ignoring case. A pattern is a regular expression.
- **The built-in list stops at prose written here,** because code and other people's history hold words it would refuse, and nobody here can reword them.
- **Reviewer text is masked, not refused:** nobody can reword what a reviewer wrote, so each match becomes `[withheld]` and the rest is sent ([D8](#4-decisions)).
- **"You committed"** means the committer's address is the one git uses in that clone.
- **Your list can let a built-in word through,** which is how a wrong match is fixed ([D6](#4-decisions)).
- **A finding holds no matched words:** only the kind, the piece of text, the line and the position. No message, log or report can carry them.

### 3.2 Your list and how TJ reads it

```toml
# The list, in a private repository of yours or a local file outside any checkout.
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
| `[guard]` is read from your user file only; in a repository's or a clone's file it is an error | Nothing a repository commits can switch the guard off or hold the list |
| `own` names the accounts whose private repositories are exempt | `tj guard status` can show it without the list, and it works with no list |
| TJ reads the list with your `gh` after checking its repository is private. A public one, or a local file inside a Git checkout, is refused. | A file in a checkout can be committed |
| A copy, readable only by you and written atomically, sits in TJ's cache folder. It refreshes at session start, on `tj guard refresh` and once a day. | A push mustn't wait on the network, and an edit to the list takes effect when you ask |
| GitHub out of reach: the copy is used. No copy: publishing is refused. | An old list is still a list; no list is not |
| A list that doesn't parse is named by line number only | A parser's usual excerpt would print the list |
| No `list`: the built-in list still applies. No `own`: every repository is guarded. | It works with no setup |

### 3.3 Which destinations are guarded

| Destination | Guarded |
| --- | --- |
| A private GitHub repository whose owner is in `own` | No |
| Any other GitHub repository: public, internal, or private under another owner | Yes |
| An Azure DevOps project, or any other host | Yes |
| One TJ can't look up, for any reason | Yes |

TJ asks for the visibility and owner each time, so a repository made public yesterday is guarded today.

### 3.4 Where it runs

| Text | Sent by | Stopped by | Part |
| --- | --- | --- | --- |
| Items: `tj item create` and `create_item` | TJ | TJ's own code, before the request is recorded | 1 |
| `tj review`'s comment and the findings it files | TJ | TJ's own code, masking each match | 1 |
| Commit messages, added lines, paths, the names on a commit, branch and tag names | `git push`, from any client or shell | Git's pre-push hook ([D4](#4-decisions)) | 2 |
| Pull requests, issues, comments, reviews and releases typed as `gh` or `az` commands | The agent's shell | Only the client's pre-tool hook ([D5](#4-decisions)); no interface of TJ's reaches it | 3 |
| A subagent's commands under TJ's drivers | The client TJ drives | TJ's own permission answer | Core steps 3 and 6 |

**Still open once built.** Each part adds the gaps it leaves to the [plan](../../plans/migration/PLAN.md):

- text a command line doesn't show, such as a variable, a script's output or `curl`;
- a `gh` or `az` command outside a TJ session;
- git's hook switched off with `--no-verify`, `-c hook.tjentic.enabled=false` or a clone's own settings, which stay your own way out;
- an agent that edits your list or settings, or words a command so the check misses it;
- a Codex hook that fails, which lets the command run until the push check catches it;
- a forge's own MCP server; a browser; a machine without TJ; a repository made public later.

### 3.5 TJ's own writes

- **An adapter that sends text takes only cleared text,** a type only the guard can build, so a new write that skips the guard doesn't compile.
- **An item's draft is cleared before its request is recorded,** so a refused draft leaves no request.
- **Reviewer text is masked before anything is filed or posted:** each finding's text, place and convention, a dismissal's reason and the built-in reviewer's output. Filing goes on as the [review design](../review-gate/design.md#24-the-verdict) says.
- **The verdict doesn't change:** a masked finding keeps its severity.
- **The terminal gets the same masked comment** when GitHub refuses it. When your list can't be read, the review ends `error` and prints the refusal, not the comment.

### 3.6 Pushes

- **TJ adds one entry to your user-level git settings:** a `pre-push` hook named `tjentic` that runs the installed `tj guard push`. Git 2.54 added hooks set in configuration.
- **It runs beside a repository's own hooks,** including with a repository's own `core.hooksPath`, and a refusal sends nothing (checked on Git 2.56.1).
- **Which commits:** those the new commit reaches and neither the old one nor any ref the clone holds for that remote reaches. With no ref for the destination, such as a first push, the whole history is checked. A deletion is passed unread.
- **In each commit:** its message, its author's and committer's name and address, and the lines and paths it adds. For a merge, a line counts as added when no parent has it. Then the ref's name, and an annotated tag's message and tagger.
- **TJ keeps the entry in effect.** Each session start asks git which `pre-push` hooks are in effect, rewrites a missing or changed user entry, and refuses a clone whose own settings switch it off, naming the file.
- **Only an installed `tj` writes the entry.** Tests and manual runs point `GIT_CONFIG_GLOBAL` at a scratch file, which joins the isolation list in `AGENTS.md`.
- **Git 2.54 is required,** list or no list: the installer and every session start refuse an older git and name the version.
- **Without `tj`, pushes stop:** an entry whose program is gone refuses every push and names it, until the entry is removed ([running it](#8-running-it)).

### 3.7 Commands agents type

This is the plan if you allow [D5](#4-decisions).

- **Both clients run a pre-tool hook** with the tool's input, and take exit code 2 with a message as a refusal.
- **`tj guard command` checks a shell command that names `gh` or `az`** as prose written here. A description in a quoted heredoc is all on the command line.
- **Exempt only when certain:** a command counts as going to your own private repository only when it is one `gh` or `az` call, with no shell operator or substitution, whose own `--repo` or `-R` names that repository.
- **A file named as the text,** such as `--body-file`, is read when the command is one plain call and the file exists; otherwise the command is refused.
- **A push that switches git's hook off is refused in a session:** `--no-verify`, `-c hook.…`, or a change to `hook.tjentic` in any settings file.
- **A hook that never ran is caught at the push.** TJ clears a session's hook record at each launch, a resume included; the hook writes it on its first run. A push in a TJ session with no record is refused.
- **Delivery:** for Claude, in the `--settings` TJ already passes at each launch, with `onFailure` set to `block`. For Codex, in TJ's own plugin copy, whose hooks TJ already trusts by hash.
- **It ends per client** when TJ's driver can veto every command of that client.

### 3.8 Commands

| Command | Does |
| --- | --- |
| `tj guard status` | Lists each row of [where it runs](#34-where-it-runs) as guarded here or not, with why; then the list's source, age and size, and `own`. Never an entry of the list. |
| `tj guard check --to OWNER/REPO` | Checks text on standard input: exit 0, or 1 with the refusal. For scripts and tests. |
| `tj guard refresh` | Reads the list again now |
| `tj guard push`, `tj guard command` | Run by git and the clients; not for typing |

Every caller prints the same refusal and exits non-zero. A place is named by what it is, such as "the branch's name". A path or name is printed only when it holds no match.

---

## 4. Decisions

| # | Decision | Chosen | Rejected, and why | Gives up | State |
| --- | --- | --- | --- | --- | --- |
| D1 | Where the check runs | On the machine, before sending | **GitHub push protection:** paid plans only, pushes only, and any writer can bypass it. **A check after publishing:** too late ([#444](https://github.com/tjentic/tjentic/issues/444)). | Text sent from a browser or a machine without TJ | Decided by the requirements |
| D2 | The matcher | TJ's own, on the `regex` crate | **gitleaks, Betterleaks, detect-secrets:** they match well but know nothing of destinations or a private list, and add a program to pin on two platforms | A scanner others maintain | Decided |
| D3 | Where the list lives | A private repository you name, or a local file outside any checkout, copied to TJ's cache | **A plugin:** loads only where a repository selects it. **Repository or clone settings:** committed or in a checkout. **The OS credential store:** the list isn't a credential. | Network at first use; a copy protected by file permissions | Decided |
| D4 | Stopping a push | Git's own pre-push hook, in your user-level git settings | **A TJ push tool with `git push` denied at launch:** Claude's launch rules aren't a security boundary, and Codex has none. **A commit-time hook:** a commit isn't published. **`core.hooksPath`:** replaces a repository's own hooks. | Git older than 2.54; a hook git lets you switch off | **Undecided: Tommy.** The vision says TJ never wraps `git`. A hook is git's own contract, not a wrapper, but it is the first thing TJ registers in git. |
| D5 | Stopping a typed command | Each client's own pre-tool hook, for this guard only | **TJ tools for pull requests and comments, with `gh` writes denied at launch:** keeps the vision as written, but misses forms, can't tell a `gh api` write from a read, and Codex has no launch rule. **Waiting for the drivers:** leaves the incidents' path open. | The vision's rule against hooks, in one named place | **Undecided: Tommy.** Needs a dated exception in the vision (see below). |
| D6 | Getting past a refusal | Rewording only; a wrong match is fixed in your list | **An override flag:** the refused agent would use it. **An off switch:** one line an agent can write. | A quick way past a wrong match | Decided |
| D7 | The built-in heated list | The `rustrict` crate, on prose written here and reviewer text | **None:** nothing is caught until you write a list. **A word list in this repository:** TJ would publish it. | Some ordinary words refused until you allow them | Undecided: Tommy, with [requirements Q1](requirements.md#7-open-questions) |
| D8 | A match in reviewer text | Mask it and send the rest | **Refuse the comment:** blocks a merge over text nobody can reword. **Withhold the finding:** its author can't learn what it said. | A masked word can make a finding harder to read | Decided |

<details>
<summary>D1: what GitHub's push protection covers</summary>

| Fact | Source |
| --- | --- |
| Custom patterns need GitHub Secret Protection, sold only on Team and Enterprise plans | [Custom patterns](https://docs.github.com/en/code-security/secret-scanning/using-advanced-secret-scanning-and-push-protection-features/custom-patterns/defining-custom-patterns-for-secret-scanning), [GitHub Advanced Security](https://docs.github.com/en/get-started/learning-about-github/about-github-advanced-security) |
| The tjentic organisation is on GitHub Free | `gh api orgs/tjentic`, 6 Dec 2026 |
| Push protection blocks pushes, web commits, uploads and REST requests, not issue, pull request or comment text | [About push protection](https://docs.github.com/en/code-security/secret-scanning/introduction/about-push-protection) |
| Anyone with write access can bypass it by giving a reason | The same page |

</details>

<details>
<summary>D5: why the clients' hook, and how it differs from what broke TJ Agents</summary>

| Route | Claude Code | Codex |
| --- | --- | --- |
| A rule at launch | `--disallowedTools`, which TJ uses today; its documentation says it isn't a security boundary | No launch option; rule files are experimental |
| The pre-tool hook | Gets the command; blocks even in `bypassPermissions` mode | Gets the command; exit code 2 blocks; a hook must be trusted before it runs |
| TJ's own interface | Headless only, and only when nothing earlier decides | Only for commands the policy sends for approval |

Checked on 6 Dec 2026 with Claude Code 2.1.337: a hook passed in `--settings` received the command in `bypassPermissions` mode, and exit code 2 refused it. Codex's hook isn't checked end to end yet; part 3 starts with that.

| TJ Agents' hooks broke on | Here |
| --- | --- |
| Cache cleanup removing the hook's files | Claude's hook is in the settings TJ passes at each launch; Codex's is in TJ's own plugin copy |
| A client upgrade | Each hook's input and refusal are the vendor's documented contract, and CI runs the pinned clients |
| Hook trust | TJ already trusts its own copies' hooks by hash at launch |
| A hook removed unnoticed | The push check refuses after a launch whose command hook never ran |

**If you say no,** part 3 adds TJ tools to open and edit a pull request and to comment, each clearing its text, and denies the usual `gh` write forms at Claude's launch. Typed commands on Codex stay open, so the requirements' done-when 4 changes first and comes back to you.

Read 6 Dec 2026: Claude Code's [hooks](https://code.claude.com/docs/en/hooks) and [permissions](https://code.claude.com/docs/en/permissions); Codex's [hooks](https://learn.chatgpt.com/docs/hooks) and [rules](https://learn.chatgpt.com/docs/agent-configuration/rules).

</details>

---

## 5. What could go wrong

| Risk | What is done |
| --- | --- |
| The list leaks through TJ | A finding can't hold matched words; a list error names a line only; the copy is yours alone; a public list is refused; tests use made-up words |
| A wrong match | Whole-word matching; one masked word in reviewer text; you allow the word in your list and run `tj guard refresh`; by hand, `git push --no-verify` stays yours |
| An agent sets out to get round it | Not prevented: the guard stops mistakes. The usual ways to switch git's hook off are refused in a session. |
| The command hook stops running | A push after a launch whose hook never ran is refused; `tj guard status` shows it; CI runs both real clients |
| Git 2.54 becomes required | The installer and session start name the version rather than leave pushes unchecked; CI runs the push cases on Ubuntu and Windows |
| `tj` removed or rolled back while the entry stays | Every push is refused, naming the program; the rollback removes the entry first |
| Load on a push | One lookup and a scan of the new commits; `regex` matches in linear time |
| GitHub out of reach | The destination counts as guarded and the copy is used; with no copy, publishing is refused |
| A failure half way | A refused push sends no ref; a refused draft records no request; a failed refresh keeps the old copy |
| Other tools' pushes | Every push from the machine runs the hook; it only adds a refusal |
| Good data destroyed | The guard writes only its copy of the list, each launch's hook record and one git setting |

---

## 6. The tests

Tests use made-up words and a fake forge, so no real list or network is needed.

| # | Case | Done when |
| --- | --- | --- |
| T1 | The table of [what the guard matches](#31-what-the-guard-matches): both kinds, words and patterns, letter case, a word inside a longer one, each row's lists, an allowed built-in word | 1, 2, 7 |
| T2 | The table of [guarded destinations](#33-which-destinations-are-guarded), a failed lookup included | 3 |
| T3 | For generated text and lists, a refusal's printed form holds no listed word | 6 |
| T4 | `tj item create` with a listed word: refused, no request recorded, nothing sent; reworded, created | 1 |
| T5 | `tj review` with a listed word in a finding, a dismissal, the built-in output and a finding to file: all sent masked, the status follows the findings, the terminal holds no listed word | 1, 6 |
| T6 | A real `git push` to a bare repository with the built `tj` as hook: a listed word in a message, an added line, a merge's resolved line, a path, an author's address, a branch name and a tag message each refuse it; a repository's own hook still runs; reworded, it succeeds | 2 |
| T7 | That push with a built-in word: refused in your message and a Markdown line; not in a code line or another committer's message; then to a private repository of yours and of another owner | 3, 7 |
| T8 | The list out of reach with and without a copy; in a public repository; inside a checkout; one that doesn't parse | 5 |
| T9 | After the other cases, output, the log, reports and the store hold no test word | 6 |
| T10 | `tj guard status` before and after setup | 8 |
| T11 | In each real client at its pinned version, `gh pr create` and `gh issue comment` with a listed word are refused before anything is sent, in Claude's bypass mode too; so are a private URL only in the text, `-R` on one call of a chain, `--body-file` after `cd`, and `--no-verify` | 4 |
| T12 | Session start refuses a git below 2.54, rewrites a missing entry, and refuses a clone that switches it off | 2, 7 |
| T13 | History already holding a listed word: a first push to a new remote is refused, new commits on top go through, deleting a listed branch goes through | 2 |
| T14 | A new and a resumed session, each launched without the hook: a push is refused | 4 |

---

## 7. Delivery

One pull request from `main`, built in this order, so a no to D4 or D5 drops only its part.

| Part | Builds | Cases | Needs |
| --- | --- | --- | --- |
| 1 | The guard, the list, destinations, `tj guard status`, `check` and `refresh`, and TJ's own writes | T1 to T5, T8 to T10 | Your yes to the design |
| 2 | Pushes: `tj guard push`, the git entry, the session-start checks and the installer's version check | T6, T7, T9, T12, T13 | Your yes to D4 |
| 3 | Typed commands: `tj guard command`, its delivery to both clients and each launch's hook record | T9, T11, T14 | Part 2, and your yes to D5 with its dated exception in `VISION.md` and `AGENTS.md` |

A new page, `docs/guard/README.md`, says how the guard works and how to run it; the [architecture](../../docs/architecture/README.md) and the items, reviews and install pages change with it.

---

## 8. Running it

| | |
| --- | --- |
| Prerequisites | Git 2.54 or newer; a `gh` that can read the list's repository, or a local list file |
| Set up | Put the list in a private repository, add `list` and `own` to `[guard]` in your user settings, and read `tj guard status` |
| A wrong match | Allow the word in your list and run `tj guard refresh` |
| Roll back | `git config --global --remove-section hook.tjentic`, then install the previous build and revert. The revert also removes the entry at session start, for machines that update themselves. |
| Removing TJ | Remove the entry first, with the same command |

---

## 9. Checklist answers

**Rust.**

| Item | Answer |
| --- | --- |
| Crates | The one `tj` package |
| Modules | New: `domain::guard` (list, kinds, pieces, findings, cleared text, audiences), `domain::guard::ports`, `domain::guard::service`, `git` (what a push sends, the hook entry), `disk` (the local list, its copy and each launch's hook record), `cli::guard`. Changed: `github` (a private file, a repository's visibility), `config` (`[guard]`), `claude` and `codex` (the hook's delivery) |
| Visibility | `pub` only for what the binary and integration tests call |
| Wiring | `main` reads settings, folders and the clock and passes the adapters in. A push or command finds its session through `domain::session::Caller`. |
| Names | `guard::List`, `Kind`, `Text`, `Piece`, `Finding`, `Refusal`, `Cleared`, `Audience`; ports `Source` and `Repositories` |
| Values | `List::parse` keeps every pattern compiled and no word empty. `Piece` is `Prose` or `Content`. `Cleared<T>` is built only by the service. `Finding` holds no text. |
| Entities and state | None: nothing has identity or is stored in the database |
| Behaviour | `List::screen` and `Audience::guarded` are methods; a small `Pieces` trait gives a draft's, comment's or push's pieces |
| Ports | `Source` (the list, from GitHub or disk) and `Repositories` (visibility and owner) |
| Wire types | The list's TOML, GitHub's repository answer and each client's hook input are `Deserialize` structs in their adapters, converted with `TryFrom` |
| Storage | Files only; the store's schema doesn't change |
| Errors | `ClearError`, `PushError`, `CommandError`, each with `Refused(Refusal)` and the list's `ReadError` (`Unreachable`, `Public`, `InCheckout`, `Invalid`). A destination TJ can't look up is guarded, not an error. |
| Panics | None |
| Crates | `regex` 1.13.2, for linear-time matching and `RegexSet`, over `aho-corasick`, which does words only. `rustrict` 0.7.39 for the built-in list, over the unmaintained `censor`. `toml` and `shlex` are already dependencies. Read 6 Dec 2026. |
| Tests | [Section 6](#6-the-tests): unit tests in `domain::guard`, integration cases in `tests/it` with real git and the fake forge |
| Toolchain | No new pin, feature or `unsafe`. CI needs Git 2.54 on both runners. |

**Configuration.** One table, `[guard]`, with `list` and `own`, in the user file only; refused in any other layer, naming the file and key.

---

## 10. Open questions

- [ ] **D4: may TJ register git's pre-push hook?** (owner: Tommy) *Recommendation:* yes. Without it no push is guarded. It makes Git 2.54 a requirement.
- [ ] **D5: may TJ use each client's pre-tool hook, for this guard only?** (owner: Tommy) *Recommendation:* yes, as a named exception like the monitor's, ending per client when TJ's driver can veto a command.
- [ ] **Which private repository holds your list?** (owner: Tommy) It is named only in your settings.
- [ ] **Requirements [Q1 and Q2](requirements.md#7-open-questions).** (owner: Tommy)
- [ ] **Does `rustrict` refuse ordinary technical prose?** (owner: whoever builds part 1) Part 1 runs it on this repository's commit messages and issue titles and lists each refusal in its pull request.

---

## 11. Status

Proposed, 16 Dec 2026. Not verified: Codex's hook end to end; Claude's `onFailure` set to `block`; the hook on the Claude Code version `clients.toml` pins; `rustrict` on technical prose; the time a large push takes; Git for Windows running the hook entry. Code read on `main` at `68a6d2fb`, 23 Dec 2026.

---

## 12. Glossary

| Word | Meaning |
| --- | --- |
| Audience | Who can read text sent to a destination: guarded, or your own private repository |
| Cleared | Text the guard has passed for one destination |
| Forge | A host of repositories and their trackers: GitHub or Azure DevOps |
| Guarded | A destination where listed text is refused |
| Heated wording | Profane or angry words, from the built-in list and your own |
| Masked | A match in reviewer text replaced by `[withheld]`, with the rest sent |
| Personal detail | A word or pattern you listed as private |
| Pre-push hook | A program git runs before it sends a push, which can refuse it |
| Pre-tool hook | A program a client runs before a tool call, which can refuse it |
| Prose written here | Text you or an agent wrote on this machine for people to read |

Sources, read 6 Dec 2026 unless noted: the [requirements](requirements.md); the [vision](../../VISION.md); the [core design](../core.md#38-permission-prompts-in-subagents) and the [review design](../review-gate/design.md); [what already exists](https://github.com/tjentic/tjentic/pull/453); Git's [hooks](https://git-scm.com/docs/githooks#_pre_push) and [2.54.0 release notes](https://github.com/git/git/blob/master/Documentation/RelNotes/2.54.0.adoc); the vendor pages in [section 4](#4-decisions); [rustrict](https://crates.io/crates/rustrict). Git 2.56.1 and Claude Code 2.1.337 checked in scratch folders.
