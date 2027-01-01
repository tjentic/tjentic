# Open and recover sessions

## Install TJentic

Install Git and a C compiler. On Debian or Ubuntu, run `sudo apt install git build-essential curl`. On macOS, run `xcode-select --install` if you lack the command line tools. On Windows, install the MSVC build tools. The installer gives the `winget` command if they're missing.

Run the installer from a clone of this repository.

```sh
./install.sh            # Linux and macOS
.\install.ps1           # Windows
```

It builds `tj` from `main` with Cargo, using the toolchain `main` pins through rustup, or any Cargo at or above the crate's `rust-version`, and installs rustup's minimal profile when there is neither. The build uses `--locked`, so it gets the dependencies CI tested, and keeps its files under TJ's cache folder (`$XDG_CACHE_HOME/tjentic/build`, normally `~/.cache/tjentic/build`, or `%LOCALAPPDATA%\tjentic\cache\build` on Windows) rather than a small `/tmp`. It puts Cargo's `bin` folder on `PATH` for new shells, removes a Python `tj` that uv installed once the new one runs, and checks that `tj --version` names the commit it built. `--branch NAME` follows another branch, `--commit COMMIT` pins one commit, given in full, `--path FOLDER` builds a checkout as it is, and `--repository URL` installs from another clone; `.\install.ps1` takes `-Branch`, `-Commit`, `-Path` and `-Repository`. The URL can't hold a password or token, or a user name other than an SSH one, because Cargo would print it and keep it in its record. Keep the login in a [Git credential helper](https://git-scm.com/docs/gitcredentials) instead.

## Set up a new computer

1. Put [Claude Code](https://claude.com/product/claude-code), [Codex CLI](https://developers.openai.com/codex/cli) or both on `PATH`. If you use T3 Code, open it once or install its `t3` command on the machine that runs the clients. A terminal alone works too.
2. Open a new terminal of your own in the project you want to work on. Run the same command on Linux, macOS and Windows.

   ```sh
   tj setup
   ```

3. Answer whether you [trust every project on this computer](#trust-a-folder), now and later. "No" or Enter skips it. Setup doesn't ask this once you trust every project, or everything in some folder.
4. Where that leaves the current project without a yes, answer for that project alone. "No" stops setup before it runs Git or a client. For a headless server use an interactive SSH terminal the first time. Piped input cannot grant trust.
5. Look for each available native command, its full path, its app program and the selected plugin revisions. If you need to sign in, run `claude auth login` or `codex login` yourself in the matching profile. Then [open a session](#open-a-session).

Run `tj setup` again after installing another client or app, or in a different project. It leaves existing trust answers alone. Outside Git it prepares the machine and skips the plugin check.

| What you see | What to do |
| --- | --- |
| A missing client | Install it only if you want to use it. One working CLI is enough. On Windows use the native program or the supported Codex npm package. |
| A command cannot be verified | Check `git --version`, `tj --version` and your client's `--version` in that terminal. Put the intended programs first on `PATH`. Setup runs the client's version check through its app program. A wrapper must forward the native version output. |
| An incompatible `tj-agent` | Rerun the TJ installer so `tj` and its app programs use the same protocol. Then reopen the app. |
| A different program beside `tj` | Check the named file first. TJ replaces only programs it made, so move your own command aside and run `tj agents`. |
| A missing or unreadable plugin | Check `tj selection`, the project's [settings](../project-standards/README.md) and access to the named publisher. Setup downloads or repairs TJ's own pinned copies and reads their skills. It reports when it uses cached pins. |
| A development build | Run the installed `tj setup` to change app settings. The checkout's build keeps separate folders. |

For personal plugins from other marketplaces, setup checks the terminal's Claude Code profile when Claude Code is available. If an install is missing, follow the printed command in that profile. Codex reports the skills it loads only when it runs. Setup leaves those personal plugins and any separate app profiles unchecked.

Setup exits unsuccessfully if a required check fails. It never installs clients, signs in or sends a model request. The checks cover the commands and the selected files. They cannot confirm which instructions reached a particular conversation.

## Open a session

From your project directory, run `tj claude` for Claude Code or `tj codex` for Codex. The launcher uses that host's executable on your PATH, account and settings. As the session starts, TJ loads the plugins your project selects, at their pins. [Set up contributor plugins](../project-standards/README.md)

To resume a **known session ID**, run `tj recover SESSION_UUID` from any directory. Replace `SESSION_UUID` with the conversation's UUID. TJ finds which client has it and opens it in the directory that client recorded, with TJ's workflow tools and the project's selected standards.

## Restart a session

`tj restart` closes a session's client and opens the same conversation again in the same tab, with the project's skills and settings as they are now.

```sh
tj restart               # an agent, for its own session
tj restart SESSION_UUID  # you, from any shell
```

- **It waits for the turn to end,** then takes a second or two. After its own restart an agent goes on by itself; after yours, the session waits for you.
- **Yours prints the model it goes on with.** Claude records one you pick with `/model` only with your next message, so a restart before that goes on with the one before.
- **It keeps the model family, effort and permissions the session has,** and takes the family's newest model, as any start does. Only [a lane that an agent judged](../lanes/README.md#here) moves it to another model. A Claude that had to be killed comes back in plan mode, and its tab says so.
- **You lose** a message half typed in it, and what it runs in the background. Its [subagents](../lanes/README.md#a-subagent) go on.
- **It is refused** for a session that is closed or that TJ didn't open, and to another session's agent. `tj recover` opens a closed one.
- **A chat in an app restarts too,** and the app shows nothing of it. After its agent's own restart, T3 Code sends the message that has it go on. In another app it goes on with your next one.
- **It is dropped, and says why,** when TJ can't prepare it, such as when a plugin can't be fetched, or can't tell for a minute what the client is doing. The client stays open as it was, and an app's chat that was to go on by itself is told so.
- **It waits up to a minute** when another process holds TJ's store as the client closes. After that the tab says why and how to open the conversation again.
- **It is refused in a conversation you opened inside Codex** with `/resume` or `/fork`, because the tab would open its own one again. It is dropped when you open one while it waits, or while Codex is in its own Plan mode.
- **Codex keeps the always-on skills' text it started with** until its next compaction.

## Start a chat in T3 Code

1. [Run setup](#set-up-a-new-computer) on each machine that runs chats, including each linked environment. For a WSL server, install and run it inside the selected distribution. When the server uses `--base-dir`, set `T3CODE_HOME` to that same absolute directory before setup.
2. In **Settings → Providers**, select the environment. Confirm the provider's **Command** (also called **Binary path**) matches the printed `tj-claude` or `tj-codex` path. The server needs the native `claude` or `codex` on its own `PATH`. Restart the server after changing its environment.
3. Start a new chat with that provider. A missing required plugin stops the first request and TJ names it. If you know the native session ID, replace `SESSION_UUID` in `tj sessions show codex:SESSION_UUID` or `tj sessions show claude:SESSION_UUID` on the same machine. The record confirms TJ registered the conversation.

Setup checks for T3 Code's launcher or local server data and edits its [server settings](https://github.com/pingdotgg/t3code/blob/main/docs/user/tools.md) in `~/.t3/userdata/settings.json` or under `T3CODE_HOME`. Avoid editing settings at the same time. It reads back the saved file. Server policy and project overrides can still affect which providers run.

- Each enabled native instance using the default command gets the full app path. Named profiles keep their own homes, environment, arguments and credentials. Other drivers stay as they were.
- For a custom command, keep it or set **Command** to the printed path yourself. For a managed Codex connection, choose **Use existing CLI** if you want TJ. Enable any disabled provider you want and rerun setup.
- If setup reports legacy settings, save the provider in T3 Code and rerun setup. Repair a malformed settings file first. For linked or read-only files, change the provider command at its source.
- To stop using TJ in T3 Code, set the command back to `claude` or `codex` and open a new chat.

T3 Code keeps its instructions, model, effort and permission mode. A [handoff](../workflows/README.md#hand-off-a-task) opens in the sender's environment. Resuming a chat keeps its items. A fork starts a separate conversation. An open Codex chat can move to another folder you trust. TJ's tools then work there, and the chat keeps the plugins and standards it started with until you resume or [restart](#restart-a-session) it. To move a Claude chat, resume it in the other folder.

Another app can use the same paths if it opens Claude with stream-json input and a session or resume ID, or Codex with `app-server` over standard input and output. A one-off question, a title or a Claude call with `--no-session-persistence` gets no standards. In a repository you haven't trusted, those calls start in an empty temporary folder, so the client loads none of the project's files or settings by itself. That is no sandbox: a path in the request can still reach the project.

If TJ asks you to restart the app after an update, reopen the chat. An open chat's program can keep running across updates, but a change to the protocol between it and `tj` needs the new program.

## Claude's permission mode

To open every `tj claude` session in one permission mode, set it in the `[claude]` table of `config.toml` in TJ's settings folder (`~/.config/tjentic`, under `$XDG_CONFIG_HOME` when that is set, or `%APPDATA%\tjentic` on Windows):

```toml
[claude]
permission_mode = "bypassPermissions"
```

- **A handoff's terminal tab opens in this mode too**, even when you switched the session that sent it to a stricter one.
- **Which launches.** TJ passes `--permission-mode=<mode>` for `tj claude`, `tj recover` and a handoff's terminal tab. `tj review` keeps its own confined mode, and `claude` started without TJ keeps yours.
- **Within a session**, you can still switch modes. A [subagent](../lanes/README.md#a-subagent) starts in the mode its session last recorded.
- **Where it is set.** Only this file sets it, for all your projects. TJ refuses a `[claude]` table in a clone's `.git/tjentic/config.toml`. The mode comes before a `permissions.defaultMode` in Claude's settings.
- **What TJ checks:** that the mode isn't empty and that the file holds no table or key it doesn't know. Claude checks the name, so any mode your Claude Code accepts works, such as `acceptEdits`, `auto`, `plan`, `dontAsk` or `bypassPermissions`, and a name it doesn't know stops the launch with Claude's own error.
- **The default:** leave the key out to keep Claude's.

The first time Claude Code opens in `bypassPermissions` it asks you to accept that mode, and remembers your answer in its profile. TJ doesn't answer for you: accept it once in the first session.

## Keep the computer awake

While TJ has work running, the computer doesn't go to sleep for being idle. There is nothing to install or start, and the screen still turns off as usual. TJ holds sleep off for:

| Work | From | Until |
| --- | --- | --- |
| A Claude session's turn | The turn starts | 5 seconds after it ends, so a turn that starts at once is covered |
| A [subagent](../lanes/README.md#a-subagent) | It starts | It ends |
| A Codex session's turn | The turn starts | It ends. Codex holds it itself, since TJ turns on its `prevent_idle_sleep` feature, which Codex still calls experimental |
| `tj review` | The review starts. When `tj` updates itself first, it also holds while it builds | It ends, and 15 seconds more when an agent ran it, whichever app the agent is in, so its next turn can take over |

An open session that waits for you holds nothing. On a server, in a container or in CI, where nothing can sleep or be asked, sessions and reviews run as they always do.

TJ asks for a power assertion on macOS, an execution state on Windows, and on Linux a systemd-logind `idle` lock and GNOME's own suspend inhibitor. To see it, run `pmset -g assertions` on macOS, `powercfg /requests` as an administrator on Windows, or `systemd-inhibit --list` on Linux.

### What TJ can't prevent

- **You put it to sleep:** closing the lid, the power button or the menu.
- **It loses power:** it is off, or its battery is empty or low enough that the system sleeps to save it.
- **A Mac that has gone to sleep** wakes by itself for seconds or minutes at a time, and on battery nothing can keep it awake then.
- **Windows laptops with Modern Standby**, on battery, end every program's hold 5 minutes after the sleep timer runs out.
- **A command Claude leaves running in the background** after its turn, such as a long test run: Claude reports it the same way as TJ's own monitor, so TJ can't tell that it is work.
- **Codex on GNOME:** Codex doesn't ask GNOME, so the computer can suspend during its turn.

### After a sleep

- **A review** that a sleep broke starts again once the computer has been awake for 30 seconds, and says so. One that finished but couldn't be posted is only posted. Each further sleep doubles that wait, up to 4 minutes.
- **A Claude session** whose turn ended in an error within half an hour of a sleep is told to go on, once the computer has been awake for 30 seconds, and longer when sleeps keep breaking its turns, up to 4 minutes. If you have gone on yourself or closed it by then, it is told nothing.
- **A Codex session** relies on Codex, which tries a lost connection again a few times. TJ can't wake a Codex session, so a turn that failed waits for you.

## Trust a folder

TJ starts no agent in a repository you haven't trusted, because the files, hooks and plugins there can run commands as you. Say yes once, in a terminal of your own:

```sh
tj trust           # every project on this computer
tj trust ~/code    # that folder and everything in it
```

Either yes holds for every agent and app, and for projects you add later. With the first, anything you download can run commands as you once you start an agent there. To be asked about projects you only want to look at, trust the folder that holds your own instead.

`tj trust` refuses to run inside an agent's session, and `tj claude` or `tj codex` run by an agent refuses instead of asking.

Your answers are in `trust.json` in TJ's state folder, so a store that starts again keeps them. An agent's own record of trust doesn't count.

### The agents' own questions

Your yes to TJ answers the agents' own questions too:

- **Codex** is told the folder is trusted, for that session only.
- **Claude Code** keeps your answers in its own `.claude.json`. Before TJ opens it in a terminal, TJ adds your yes there, where it covers all that Claude's own answer would.
  - Nothing else in the file changes, and TJ writes it under the lock Claude's own sessions use.
  - Claude started without TJ then doesn't ask there either.
- **Claude Code still asks** in these cases:
  - **Outside Git, your yes was for one folder alone,** or none was needed because it holds no agent's files. Claude's answer also covers the folders inside, so TJ passes on only a yes from `tj trust <folder>` or `tj trust`.
  - **A bare repository is kept as `.git`** in a folder with its worktrees. Claude's answer covers everything in that folder, so say `tj trust` for the folder, not only for the repository.
  - **Your yes covers one worktree of a bare repository,** and not its Git folder. Claude's answer is for all of its worktrees.
  - **A Git folder that worktrees share has a name of its own.** TJ passes on a yes for one named `.git`, `.bare` or `<name>.git`, or a submodule's. For any other, where Claude keeps the answer depends on its version.
  - **An accent in the folder's path is stored apart from its letter,** on Linux or Windows. Claude looks such a path up by another name.
  - **You start in your home folder,** whose answer Claude never keeps.
  - **Claude has no `.claude.json` yet,** or TJ can't read or lock it.
  - **Your profile has the older `.config.json`** with anything in it, which Claude reads in place of `.claude.json`.

`tj handoff` doesn't move work to Claude at a usage limit where Claude would still ask.

### Where you haven't said yes

- **When TJ asks.** `tj claude`, `tj codex`, `tj recover` and a handoff's new tab ask before they start anything. That yes covers the repository, its worktrees and the folders inside it, for every agent, so in a worktree the question names the repository's main folder. It names the Git folder instead for a bare repository, for a submodule with worktrees, and where the main folder is or holds your home folder. A repository inside it needs its own.
- **Outside Git,** TJ asks only about a folder that holds an agent's files, such as `.claude/`, `.codex/`, `.mcp.json`, `CLAUDE.md` or `AGENTS.md`. The yes is for that folder alone. A folder whose `.git` leads to no repository that names it counts the same way: each folder inside needs its own.
- **Folders above** the one you start in are asked about too when they hold such files, because agents load them. Your home folder is never asked about.
- **After "no",** or where no one can answer, nothing starts, and TJ says which folder needs a yes and how to give it. For a folder that isn't a repository, `tj claude` or `tj codex` in the folder you start in asks about it alone, while `tj trust <folder>` trusts everything in it. An app shows the same.

### What a yes for a folder covers

- **Your home folder** covers every project in it.
- **Worktrees** of a repository in the folder are covered wherever they are. A yes for a worktree's own folder covers that worktree alone, and `tj trust` then names the command for the whole repository, with its main or Git folder.
- **What is outside still needs its own yes.** That includes where a link in the folder leads, and a folder above it that holds an agent's files, which TJ asks about in the same run.

### Take a yes back

Run the same command again and answer no. Conversations already open go on until they next start.

- **`tj trust`** takes back the yes for every project. TJ lists the yeses you gave to folders and repositories, which stay.
- **`tj trust <folder>`** takes back every yes that named that folder, also the one you gave when `tj claude` asked, and even once the folder is gone. TJ says so before it asks when there is one. It lists the yeses inside it, which stay.
- **Claude Code's own answer stays,** so Claude started without TJ still opens there without asking. To take it back, remove `hasTrustDialogAccepted` from that folder's entry in Claude's `.claude.json`.
- **Where a wider yes covers the folder,** `tj trust <folder>` names it and the command that takes it back.

An older `tj` that doesn't know these yeses starts nothing until you update it. Neither does a chat it opened in an app, so reopen that chat.

## Memory notes

A memory note is a correction or fact the agent saves for later sessions. In a TJ session it is temporary: it names the GitHub issue or pull request that will make it needless, such as a change to a skill, and goes once that ships. TJ does this in every repository, for both clients.

- **Saving one.** The agent calls TJ's `write_note` tool, with a description of one line and at most 200 characters. It refuses a note that names no replacement, or one that is closed or that your `gh` sign-in can't read. If GitHub can't be reached it saves the note and says so. A character in the description that a person couldn't see is saved as its code, such as `\u{202e}`. Claude's own tools can't change the notes.
- **At each start**, TJ asks GitHub about every replacement, for at most 10 seconds. A note whose pull request merged, or whose issue closed as completed, moves to the archive, and TJ says which.
- **What stays is listed** for you and the agent: a note that names nothing, one whose replacement closed without shipping or can't be read, and one TJ couldn't move. When time runs out, the next start begins at another note.
- **Where they are.** `tjentic/memory/notes/` in the clone's Git folder, shared by its worktrees, with the archive beside it in `archive/<date>/`. TJ never deletes a note. To bring one back, move its file into `notes/` and add its line to `MEMORY.md`; to drop one, delete both yourself.
- **Your existing notes.** The first start in a clone copies the Markdown files of the notes Claude kept for that repository and leaves the originals alone. `claude` started without TJ keeps using the originals.
- **Which folder is copied.** Only Claude's own default folder for the repository, `projects/<repository>/memory` in its profile, following no link. Where your Claude settings name another with `autoMemoryDirectory`, TJ copies nothing from it and says so once, naming it, so you can move those notes yourself.
- **Codex** gets the notes' index in its instructions, quoted and called saved notes rather than instructions, at most 200 lines or 8 KiB of it.
- **What the check found** is quoted the same way in both clients' instructions. In quoted text, a character a person couldn't see is shown as its code.
- **Codex's own memories are off** in TJ sessions (`features.memories=false`), whatever your settings say. This is TJ's default, not yet the maintainer's decision. `codex` started without TJ keeps your setting.
- **A folder you haven't trusted** starts no session, and `write_note` saves nothing there, as [Trust a folder](#trust-a-folder) says.
- **When something fails**, the session still starts, without what TJ couldn't read, and TJ says what failed. `write_note` fails with its reason. `tj claude` itself stops on Claude settings it can't read.
- **Turned off.** If you turned Claude's memory off, it loads no notes.

Current limits:

- A script can write to the folder; the next start lists what it left.
- The replacement can't yet be an Azure Boards item.
- Where managed settings set `autoMemoryDirectory`, Claude keeps its notes in that folder, not TJ's.
- For a repository whose path is over 200 characters, TJ copies none of Claude's notes and says so: Claude shortens such a path, so TJ can't tell its folder from another repository's.
- TJ reads only your own Claude settings for a folder they name, so it says nothing of one that managed settings or a repository's name.

Why it works this way:

- **Temporary**, because a correction belongs in a skill, an instruction file or code, where it is reviewed and holds for everyone.
- **Only TJ writes**, because a permission rule matches a path, not a note's text, so only a tool can check that a note names its replacement.
- **Checked at start**, because a note reaches a session only through the index loaded then.
- **Archived, not deleted**, because a closed issue doesn't prove that the change covers the note.
- **No Codex memories**, because a background model writes them from whole chats, with nothing to name a replacement.

## Session names

A tab's name starts with the work items its session owns, in the order it took them, then says what the work is: `#620 #622 Review comment split`. An item of another GitHub repository has its repository's name, such as `press#14`, and one of another Azure organization is `AB#7`.

- **A handoff** names the tab or window from the ITEM and the [title](../workflows/README.md#hand-off-a-task). The recipient owns each tracker item in ITEM once it takes the handoff.
- **`tj recover`** names the tab again: the items the session owns now, then the name the conversation was given, or else the title TJ recorded. A session that owns no item and that TJ never named keeps the name its client gives it.
- **While the session runs in Kitty with remote control on, or in tmux**, TJ looks at the tab's name every 5 seconds:
  - When you, the agent or the client changed it, TJ puts the items back at its start and leaves the other words.
  - An item the session starts to own appears, and one it no longer owns goes, also when its pull request merges.
  - Two sessions in one tab each add their own items. Until one of them ends, the other words stay as they are, whatever the client calls its window.
  - When a session that `tj handoff` didn't open ends, TJ takes its items out. The tab keeps a name you gave it, or else is called what it was before.
- **In other terminals**, which don't say what a tab is called, the name stays as the tab opened. On Windows `tj recover` leaves the tab's name to the client.
- **A new Codex session** isn't known to TJ until its screen exits, so its tab shows the items it was handed, and those it takes later appear once you recover it.

A Claude session gets the tab's name for itself as it opens: Claude Code shows it in its prompt box and session picker, and other sessions list and message it by that name. TJ doesn't yet name a Codex thread ([#447](https://github.com/tjentic/tjentic/issues/447)).

`tj claude` and `tj codex` leave a new tab's name to the client until its session owns an item.

## What an agent can do to other sessions

An agent can't close another session's tab in Kitty or tmux, or on Linux ask its `tj` to end. You can do both, as in any terminal.

- **Tabs, in Kitty and tmux.** Claude and Codex start without the address of Kitty or tmux: `KITTY_LISTEN_ON`, `KITTY_PUBLIC_KEY`, `TMUX` and `TMUX_PANE`. The session's `tj` keeps it, to open and name tabs.
- **tmux.** Each session's agent has a tmux server of its own. To attach to what it runs there, ask it for its `TMUX_TMPDIR`, then run `TMUX_TMPDIR=<that folder> tmux attach`. A server it leaves running outlives the session. A Claude session finds it again when you recover it, and so does a Codex session you had recovered before. After `/clear` it doesn't: the server still runs, under the folder it had.
- **`tj` processes, on Linux.** A `tj` keeps running when another session's agent asks it to end, with `SIGTERM`, `SIGINT`, `SIGQUIT` or `SIGHUP`. That covers the session's own `tj`, `tj watch`, `tj mcp`, `tj review`, an update, and the background runtime, which every session uses. TJ sends the agent a message that says whose session it is, at most one a minute for each session. A Claude session gets it at once, and a Codex session when you next open it.
- **Your own `kill`** counts as an agent's when you type it as `!kill` in Claude, or in a terminal or editor that an agent opened. Close the tab instead.
- **A `kill` that has gone** before `tj` could see what started it is refused too, unless it is a `SIGHUP`. That happens now and then with `pkill` or `/usr/bin/kill` on a busy computer: send it again, or close the tab.

This doesn't stop an agent that uses `kill -9`, ends a client itself, looks up the terminal's address, or has systemd end a session. Nor does it stop an agent's close command in another terminal that takes commands, such as WezTerm, Zellij or GNU screen. On macOS and Windows any program can end a `tj`. A session that an older `tj` started keeps the terminal's address until you open it again.

## Keep TJentic current

`tj` checks that it is current before it starts or resumes a session, and before anything asks a gate it doesn't know:

| Checks | What |
| --- | --- |
| Every time | `tj claude`, `tj codex`, `tj review`, `tj recover` with a session, `tj handoff` with a task or `--retry`, `tj fork`, an [answer to a judgement](../lanes/README.md) that opens a tab, given to a command or a tool, and each chat an app starts or resumes through TJ |
| Only when this `tj` can't use the repository's `[gates]`, as when `main` gains a gate only a newer build knows | `tj lane`, `tj item create`, `tj register`, `tj sessions link`, and the `lane`, `create_item` and `watch_pull_request` tools |
| Never | Every other command and tool |

To check, `tj` compares the commit it was built from with the commit its branch names now, using `git ls-remote` at the URL Cargo's install record (`.crates2.json`, beside Cargo's `bin` folder) names.

An open session's tools keep working after an update: the installed `tj` answers each call, so nothing needs restarting. A tool that updates TJ itself has the new build answer that same call. When an app's chat updates TJ, restart the app if it says so. The next command that checks also brings the programs that apps start, `tj-claude` and `tj-codex`, to the new build, so an update that stopped halfway finishes then.

If the build is behind, `tj` copies its store, has Cargo rebuild it from the branch with the toolchain the branch pins, and runs the command again from the new build, in the same terminal. The build reuses TJ's cache folder, so it compiles only what changed; clearing the folder costs one cold build. Press Ctrl-C to stop an update; nothing starts, and the next command tries again. Two `tj` never update one install at once: the second waits for the first and starts its build. A background runtime of the old build retires when the next session connects and finds its program replaced.

The copy is `<store>.<time>.<commit>.bak` beside the store, named for the store file and the build that wrote the data. `tj` keeps the newest copy of each of the last three builds copied. A build whose schema is new then [updates the store](#when-an-update-changes-the-store). A copy that fails stops the update.

`tj` starts nothing, and says why and what to do, when it can't check or update: the network is down, the branch is gone, `git` or `cargo` isn't on PATH, the build failed, or Cargo installed nothing new. It also refuses, before running `git` or `cargo`, an install that follows a branch at a URL holding such a login: install it again from the URL without it. On Windows, which can't replace a running program, it refuses a build that is behind and prints the `cargo install` command to run once every `tj` is closed; running `install.ps1` again does the same. At a plain shell the message adds that `claude` and `codex` still run on their own. Inside a Claude or Codex session it tells the agent to report the refusal instead.

A build installed from a folder or pinned to a commit starts with a one-line notice, because neither follows a branch. A build run where Cargo built it, such as `cargo run`, starts as it is.

### Roll back

To roll back, close every `tj` tab and stop the background runtime, which keeps the store open while a wait remains, and on Windows keeps `tj.exe` from being replaced. Do it in a shell of your own, since on Linux TJ [refuses an agent](#what-an-agent-can-do-to-other-sessions):

```sh
pkill -f 'tj runtime$'                # Linux and macOS
taskkill /IM tj.exe /F              # Windows, once no tj review is running
```

An earlier build may not know a yes for [every project, or for everything in a folder](#trust-a-folder), and would then start nothing. Take those back first: run `tj trust`, and `tj trust <folder>` for each folder, and answer no. The earlier build then asks about each repository again. If it is already installed, delete each entry whose `kind` is `computer` or `everything` from `trust.json` in TJ's state folder.

Then install the earlier build pinned to its full 40-digit commit; in a clone, `git rev-parse` gives it from the 12 digits in a `.bak` name:

```sh
./install.sh --commit COMMIT
```

Then put the store back, in TJ's state folder:

1. If the later build had a new schema, move its store file, the newest `store-….sqlite3`, out of the folder.
2. Take the newest `.bak` for that commit. The store it belongs to is the part of its name up to `.sqlite3`.
3. Delete that store's `-journal` and `-wal` files if they exist, then copy the `.bak` over it.

Anything written after the copy is lost. A pinned build isn't updated: run `./install.sh` to follow `main` again.

## Find a past conversation

Use `tj recover` to list Claude Code and Codex conversations or search their text, including conversations you started with plain `claude` or `codex`. Those of [subagents](../lanes/README.md#a-subagent) are left out. When you know the exact UUID, resume it from any directory.

```sh
tj recover
tj recover --search "the phrase you remember"
tj recover --all --search "the phrase you remember"
tj recover SESSION_UUID
```

From a Git checkout, the default listing includes conversations from its registered worktrees and their subdirectories, but not from a repository nested inside them. Outside Git it uses the current directory and every directory under it. Use `--all` to list or search every project's conversations from any directory, `--limit N` for more results, and `--json` for scripts. Each result shows its provider, session ID and recorded directory. `[directory missing]` marks a deleted worktree. `[interrupted]` marks a session whose TJ terminal stopped without exiting, for example when the computer shut down. A conversation linked to a tracker item shows that item.

Claude conversations are read from your Claude profile (`CLAUDE_CONFIG_DIR`, normally `~/.claude`). Codex conversations come from Codex's own history service for the current account, so archived sessions are not listed. [Codex thread listing and search](https://github.com/openai/codex/blob/3d86e43b075adeba2193ec5c22ac92f55afd82e6/codex-rs/app-server/README.md#local-history-by-account)

`tj recover SESSION_UUID` opens the session through the same launcher as `tj claude` and `tj codex`, so the resumed host has TJ's workflow tools and handoff instructions and receives the project's selected standards. It refuses, without starting anything, when:

- the recorded directory no longer exists;
- another TJ terminal still has the session open;
- Claude still has the session open in a process outside TJ;
- Codex reports an active writer. Close any terminal using the session and retry. Codex's app-server daemon can retain a thread after its last terminal closes. If that happens, finish other Codex work, run `codex app-server daemon stop`, then retry the same session ID. An ordinary reboot also releases the writer.

It also refuses in a folder you haven't [trusted](#trust-a-folder), after asking where you can answer. TJ keeps that answer itself, because an agent's own record can't be relied on: Claude Code 2.1.332 resumed without asking in a directory whose trust had been revoked, and Codex 0.172.0's own `codex resume` re-trusted the directory, with or without TJ.

Recovery was first verified by hand on Arch Linux with Codex 0.172.0 and Claude Code 2.1.332, with the Python `tj`. CI's native session recovery jobs run the Rust `tj`'s recovery against the pinned clients on Linux and Windows.

## Link a session to a tracker item

A session and a tracker item each exist on their own. Link them, with an optional role, when the work belongs together. One session can work on several items, and one item can have several sessions but only one `owner`, the default role: linking a session as its owner makes the one before a `former-owner`. A repository can [stop a session taking an item](../items/README.md#keep-an-item-with-its-owner) that another open session owns.

```sh
tj sessions link --session claude:SESSION_UUID --item https://github.com/OWNER/REPO/issues/42 --role reviewer
tj sessions show claude:SESSION_UUID
tj sessions linked --item https://github.com/OWNER/REPO/issues/42
tj sessions items
```

An item is a GitHub or Azure Boards URL, any other absolute URL, or `provider:scope:id`. In a project that [selects a tracker](../items/README.md), a bare `42` or `#42` is an item of the one it uses by default, and an address is read as any tracker it lists spells it. Elsewhere it is refused, because a repository's Git remote does not decide its tracker.

## When an update changes the store

TJ keeps sessions, tracker links, managed launches, worktree claims, items, handoffs, waits, messages and reports in its store, a file in TJ's state folder. Each schema has a store file of its own, such as `store-20261220000000-3f9a1c02.sqlite3`; the first was called `store.sqlite3`.

1. **The first `tj` whose schema is new updates the store**, whichever command it runs. It copies the older store, brings the copy to the new schema and carries on with that. Nothing has to be closed first.
2. **It seals the older store**, so nothing more is written there, and keeps it. A backup from just before the seal stays beside it, as `<store>.<schema>.<time>.bak`.
3. **It starts the new background runtime**, which takes over the waits on pull requests.
4. **It names the sessions still running the older `tj`:**

   ```text
   tj: the store was updated. 2 open sessions run the previous tj; restart each when it suits you:
     tj recover SESSION_UUID   #611 Work item fields
     a new Codex session in /home/you/shop: close it, then tj recover finds it
   ```

Restart each when it suits you. Until then:

- Its conversation carries on, and `tj` commands in its shell and its built-in `tj` tools work, since the installed `tj` answers them.
- Its `tj watch` ends. Started again, it listens to the new store.
- `tj sessions outdated` lists it, whichever project it is in.

A review event or message that was on its way to a session as the store was updated gets 5 seconds to be recorded. After that TJ records it as `uncertain` and never sends it again on its own. `tj item status` shows it for an item with a handoff or a registered wait.

If the state folder held another store that wasn't sealed, such as one an older install made for itself, `tj` names it. Its records are still in that file, but not in the store `tj` now uses.

| What `tj` says | What to do |
| --- | --- |
| It cannot update the store from a schema | The older store stays in use, and open sessions carry on. The rest of the message says what failed; the next `tj` tries again |
| Another `tj` is still updating the store | Try again once it ends. `tj` waits a minute for it |
| Another `tj` is still creating a work item | Try again once it ends. The update waits a minute for it, since the item could otherwise be created twice |
| The store is newer than this build | Update `tj` |
| The store is too old to update | It is from before 5 December 2026. Move the file `tj` names elsewhere, and the next `tj` starts with an empty store |
| The store was replaced, and the one that replaced it is gone | Restore the backup it names, as [rolling back](#roll-back) does |

An unfinished request to create a tracker item, made with a build from 5 to 23 December 2026, stays only in the older store: make it again. `tj` deletes no sealed store and none of these backups, and never opens the Python build's `workflows.sqlite3`.
