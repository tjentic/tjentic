# Set up contributor plugins

A project selects its contributor plugins in its own settings, and every `tj claude`, `tj codex` or [app chat started through TJ](../sessions/README.md#start-a-chat-in-t3-code) loads them. Nothing needs installing or updating by hand. Run `tj selection` to see what this project's sessions load and the commit each is pinned to.

- **What loads.** TJ loads what the project and your clone's [personal layer](#personal-standards) select, and adds no standards plugin of its own: where neither selects one, a session gets none. No session starts in a repository you haven't [trusted](../sessions/README.md#trust-a-folder). A terminal Claude session also gets TJ's monitor plugin, which runs `tj watch` and holds no standards.
- **At their pins.** As the session starts, TJ reads the `tommystandards` marketplace's pins from GitHub and loads each selected plugin from a copy it downloads at its pin. A session that selects no plugin reads no marketplace and doesn't ask `gh` for a token.
- **Checked copies.** A copy that changed on disk is replaced from the pin, and a plugin that can't be had at its pin stops the start, naming it.
- **Skills to every agent.** Each plugin's skills reach every agent through the client's own skill list, as [how standards reach agents](#how-standards-reach-agents) says.

## Project selection

A project names the plugins it uses and never holds a commit. It declares a marketplace under `marketplaces` in Codex (`.codex/config.toml`) or `extraKnownMarketplaces` in Claude (`.claude/settings.json`), then enables each `plugin@marketplace` ID in the same file. The marketplace pins the commit of every plugin it lists, and TJ requires the installed plugin to match that pin.

Every plugin the tommystandards organization publishes comes from one marketplace, [tommystandards/marketplace](https://github.com/tommystandards/marketplace). Its plugins are named `<plugin>@tommystandards`. Claude installs the plugins a plugin needs, but Codex doesn't, so a project lists, in both settings files, each plugin a selected plugin needs.

```json
{
  "extraKnownMarketplaces": {
    "tommystandards": { "source": { "source": "github", "repo": "tommystandards/marketplace" } }
  },
  "enabledPlugins": { "<plugin>@tommystandards": true }
}
```

```toml
[marketplaces.tommystandards]
source_type = "git"
source = "https://github.com/tommystandards/marketplace.git"

[plugins."<plugin>@tommystandards"]
enabled = true
```

TJ reads only the `tommystandards` marketplace. A session leaves out another marketplace's plugins and names them as it starts; whether a repository can name a marketplace of its own is still open. Run `tj selection` in a checkout to see its selection.

## What a session loads

A session loads the plugins selected on the project's default branch, plus any the checkout's own branch added, so a session saved in an old worktree resumes with the current plugins. TJ only reads the worktree's files.

- The default branch is the one a remote's `HEAD` names (`origin`'s where several do) as last fetched, or the local branch when it already contains that commit. A repository without such a remote uses its main worktree's commit. A remote `HEAD` that names a missing branch is refused with the commands that repair it. TJ ignores the Git variables a hook or alias sets to name a repository, such as `GIT_DIR`, so the directory decides.
- A plugin that a branch removes stays selected until the removal is merged. This includes a removal that reached the checkout from a default branch newer than the last fetch.
- A marketplace declaration that a branch changes applies on that branch. A relative local marketplace that the checkout doesn't declare is read from the main worktree.
- When TJ can't read what the branch selected where it left the default branch, the session keeps every plugin the checkout names. The checkout's marketplace declaration then applies only to a marketplace it takes a plugin from that the default branch doesn't.
- A [replaced marketplace](#replaced-marketplaces) is never selected.

Codex enables only what a folder's settings name, so TJ passes the selection as `-c` settings to each Codex process that starts or resumes a session in a terminal. In an app, one Codex process can hold chats from several projects, so TJ puts the selection in the `config` of each request that starts, resumes or forks a thread, and takes the app's own choices for those plugins out of the request and the process's arguments. Two cases get no selection:

- A pull-request notice for a Codex session waits, pending, until TJ can check a Codex thread before waking it.
- Codex asks you to review a plugin's hooks only in a folder whose own settings enable the plugin.

Claude gets each plugin from TJ's copy with `--plugin-dir`, and TJ turns off, for that session only, every install of a plugin from the `tommystandards` marketplace or one it replaced, so an install in your profile never takes the place of the pin. Codex gets the copies TJ holds under its plugin cache, with every other copy of TJ's plugins turned off.

A publisher's `SessionStart` hooks still run in both clients.

## How standards reach agents

Every agent a session starts works with the plugins TJ loaded, at their pins: the session itself and each [subagent](../lanes/README.md#a-subagent), which TJ runs as a client of its own. The clients' own subagent tools are off, except in an app's chat.

| What | How it reaches agents | Cost |
| --- | --- | --- |
| Every skill of a selected plugin | The client's own skill list: each skill's name and description, from the session's first request. An agent reads a skill's text when it uses the skill. | About 5,800 tokens for this repository's selection |
| An always-on skill's text | TJ's instructions, from the first request: Claude's system prompt, or Codex's developer instructions | Its text, which TJ adds once |
| The text of a skill that covers a step | TJ's hook, before an agent first takes [such a step](#skills-before-a-step) | Its text, once for each agent that takes one |

### Room for every description

Claude gives its skill list 1% of a model's context window by default. Past that, it drops descriptions, least-used first, and keeps only the names.

A 200,000-token model has room for about 8,000 characters, and this repository's selection takes about 20,000.

So TJ sets Claude's `skillListingBudgetFraction` in the `--settings` it passes:

- **The selected skills get room of their own.** TJ counts each one's name and frontmatter, or its whole file when the frontmatter has no description, and gives that room in a 200,000-token window. A larger window keeps the room it doesn't use.
- **Every other skill keeps the share it has without TJ,** on top: the largest your own or the project's Claude settings set, or Claude's 1%. Those are Claude's own skills, your `~/.claude/skills`, a project's `.claude/skills` and other marketplaces' plugins that your personal layer doesn't select, which TJ doesn't read. If they outgrow that share, Claude drops descriptions, the selected skills' included, as it would without TJ.

### Always-on skills

A skill is always on when its `SKILL.md` frontmatter sets `always-on` under `metadata`, the map both clients leave to a skill's authors:

```yaml
---
name: voice
description: Use when writing any reply to the user.
metadata:
  always-on: true
---
```

- **TJ reads the field from whatever is selected.** It names no standard. It reads the skills Claude lists: each folder holding a `SKILL.md`, directly in a plugin's `skills/` or in a folder its `.claude-plugin/plugin.json` names under `skills`, such as `skills/conventions/`, and nothing deeper.
- **Each always-on text goes in a tag** naming the skill as both clients do: `<skill name="<plugin>:<name>">`.
- **What the field takes.** `true` or `false`, written plain or as a string; leaving it out means false.
- **What stops the start, naming the file:**
  - Any other value, an empty one, or `always-on` at the frontmatter's top level instead of under `metadata`. One nested under another key, such as a misspelled `meta:`, isn't read and marks nothing.
  - Frontmatter that isn't YAML and has a line opening with the key `always-on:`.
  - An always-on skill that isn't UTF-8, or whose folder name holds a space, a quote, `<`, `>` or `:`.
  - Two skills of one plugin in folders of one name, when each is always on or [covers something](#skills-before-a-step).
- **What doesn't stop it.** A skill with none of the keys TJ reads is read only for its size: its file needn't be UTF-8, and its frontmatter needn't be YAML unless a line opens with one of those keys. The clients read it as usual, and a description that merely says "always-on" marks nothing. Nor does a folder, link or `SKILL.md` that can't be read, which no client lists either.

In a terminal, Claude takes TJ's instructions in a file of the launch's, through `--append-system-prompt-file`. In an app, TJ adds them to the `appendSystemPrompt` of the message that initializes the chat, and to a Codex thread's `developerInstructions` as it opens. When the standards changed since a Codex chat last had them, its next turn carries the new text once. A subagent that Claude starts by itself, as an app's chat or a skill with `context: fork` does, gets the always-on texts alone, without TJ's own hints, through `--append-subagent-system-prompt-file`, which `claude --help` doesn't list. Claude Code 2.1.358 ignores it in a terminal session, where TJ starts [subagents](../lanes/README.md#a-subagent) itself, each with the full text.

Codex takes them in `developer_instructions`, after your own developer instructions and the launch's label.

### Skills before a step

A skill can name the files and commands its text is about, under `metadata` in its `SKILL.md`. Each key takes a pattern or a list of them:

```yaml
---
name: pages
description: Use when writing a page under docs/.
metadata:
  covers-files: ["docs/**/*.md", "**/README.md"]
  covers-commands: gh pr create
---
```

| Key | What a pattern covers |
| --- | --- |
| `covers-files` | Writing a file whose path from its repository's root matches. `*` stays in one folder and `**` crosses folders, and a pattern takes no braces. Reading a file, or writing one outside any repository, is never covered |
| `covers-commands` | A command by its first words, whatever folder its program is in. Options and their values may stand between them, so `git commit` covers `git -C docs commit -m x`. A word starting with `-` may stand anywhere later, and is matched as written, so `-a` doesn't cover `-am`. Leave out an option's value: `gh api --method` covers each way to write it, and `gh api --method POST` misses `gh api repos/x --method POST` and `--method=POST` |

An always-on skill needs neither, since every agent starts with its text. A pattern that could cover nothing, an empty value, or a key outside `metadata` stops the start, naming the file.

A repository chooses what happens when an agent is about to take a step that such a skill covers and hasn't had the skill. Set it in `.tjentic/config.toml` and merge it: TJ reads it from the main branch of the repository the session was launched in, so a branch can't change it.

```toml
[gates.skills.unread]
mode = "refuse"
```

| Value | What TJ does |
| --- | --- |
| `refuse` | Stops the step before it runs and gives the agent the whole text of each skill. The same call, made again, goes through |
| `warn`, the default | Lets it, and names the skills for the agent to open and check the step against |
| `off` | Lets it, and says nothing |

- **What a step is:** a call to edit, write or patch a file, a shell command, or one of TJ's own tools that does what a command does, such as `create_item` for `tj item create`.
- **What a shell command writes:** TJ reads the command without running it: its redirections, and what `tee`, `cp`, `mv`, `sed -i`, a patch or a script in the command writes. It leaves out a file only the running shell could name, and doesn't read less common forms, such as a patch piped from another command, so only the commit catches their files. A write through a link to a file or folder counts under the link's name and its target's.
- **What a commit writes:** `git commit` counts as writing every file its repository has changed, staged or not, so a file written in a way TJ couldn't read is still caught before it is committed. To list the files, TJ runs no monitor, filter or other program that the repository's settings name.
- **Where a commit goes:** the folder the command runs it in. Where only the running shell could name that, the call's own folder stands for it.
- **A repository the same command starts:** one it clones, adds as a worktree or makes with `git init` in a new folder counts as having no changes. After `git init` in a folder that is already there, a commit is checked as if `git init` hadn't run.
- **A commit with `--git-dir` or `--work-tree`:** it is checked where the two name one checkout. With `--git-dir` alone, that is where the command runs in the checkout's root, since Git takes that folder as the work tree.
- **A repository apart from its files:** a commit to one, such as a home folder kept in `~/.dotfiles`, isn't checked, and `tj report` says so. TJ doesn't see a repository named by a variable such as `GIT_DIR`.
- **What an agent has had:** a skill TJ gave or named to it, one it opened with Claude's `Skill` tool, and one whose `SKILL.md` a command of its named, once that command wasn't stopped. Each subagent has its own record, compacting a conversation clears that agent's, and each launch starts empty.
- **When TJ can't tell:** what it can't read stops nothing, the rest of the step is still checked, and `tj report` lists the first reason in each launch, once a call goes ahead. When only the `[gates]` table can't be read, TJ warns.
- **What it can't stop:** it catches mistakes. Of several calls an agent makes at once, only the first to be covered by a skill is stopped. Turning off every hook in Claude's settings turns this one off too.

TJ asks through a hook that each client runs before such a call:

- **Where it runs:** in a terminal and in an app's chat, given for that launch alone and beside your own hooks. A session whose skills cover nothing gets no hook.
- **When it fails:** a hook that fails, or takes longer than 20 seconds, lets the call through.
- **An app's own Codex hooks:** those it gives one chat run beside TJ's. Those it gives Codex's app-server as `-c` arguments don't run in a chat that gets TJ's.
- **What you see:** Claude notes in its screen that the hook ran after a compaction.

### Running sessions

A running session keeps the pins it started with. TJ reads the marketplace only as a session starts, so a pin that moves reaches the next session, or this one when `tj restart` or `tj recover` opens it again. Codex keeps the original instructions in the thread history until its next compaction. When an app resumes or forks a thread whose standards have changed, TJ gives Codex the current text once on the next turn. After compaction only the current instructions remain.

A Codex thread that an app resumes while it is still open also gets the current [skills that cover a step](#skills-before-a-step):

- **From then on:** its steps are held to those skills. A new text of one the agent has had comes only after a compaction.
- **Without a hook:** a thread that opened when no skill covered a step gets none of them until the app closes and reopens it, and `tj report` says so.

## Replaced marketplaces

A session turns off the plugins of the marketplaces the central marketplace replaced, `tjentic`, `tjentic-project`, `tjentic-rust`, `tjentic-python` and `tjentic-learning`, in both clients. It changes nothing in your profile.

## Personal standards

A repository can adopt a personal standards plugin by selecting it the same way. Its rules then apply in that project. TJ adds no standards plugin of its own and turns off, for the session, a `tommystandards` plugin your native profile enables, so a plugin you want in every project is selected in each clone's personal layer, below.

One clone can also select plugins for you alone, in its personal layer: `plugins = ["<name>@<marketplace>"]` in `tjentic/config.toml` in the clone's Git folder (`git rev-parse --git-common-dir`). Every worktree of the clone shares it, Git never commits it, and its other keys belong to other features. A `tommystandards` plugin there loads at its pin in both clients, as a project's does, and `tj review` applies it too. A plugin from another marketplace is named as the session starts, and TJ neither pins it nor reviews against it: the client loads it as its own settings say. An entry that isn't one plugin of one marketplace, or that names a [replaced marketplace](#replaced-marketplaces), stops the start, naming the file.

Each client that loads such a plugin lists its skills, and the session also gets its always-on skills' text and those of its skills that [cover a step](#skills-before-a-step), which TJ reads from where that client installed it:

| Client | Where TJ reads it | Until it is installed |
| --- | --- | --- |
| Claude | Its install at user scope, or at local or project scope anywhere in this repository | A session refuses to start, and says to run `claude plugin install <name>@<marketplace> --scope local` |
| Codex | The skills Codex says it loads, through its app-server's `skills/list` | A session gets none of its text, as Codex lists none of its skills; `codex plugin add <name>@<marketplace>` installs it |

Two plugins of one name, from different marketplaces, can't both have a skill of one name that is always on or covers a step, and the start is refused.

Projects using the older Markdown updater should remove its delimited section from their instruction files when adopting these plugins. Keep handwritten instructions around that section. The old `.tjentic/standards.toml` selected individual documents. The selected plugin delivers the instructions maintained by its publisher.
