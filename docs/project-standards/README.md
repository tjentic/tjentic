# Set up contributor plugins

A project selects its contributor plugins in its own settings, and every `tj claude`, `tj codex` or [app chat started through TJ](../sessions/README.md#start-a-chat-in-t3-code) loads them. Nothing needs installing or updating by hand. Run `tj selection` to see what this project's sessions load and the commit each is pinned to.

- **What loads.** TJ loads what the project and your clone's [personal layer](#personal-standards) select, and adds no standards plugin of its own: where neither selects one, TJ loads none, and a plugin your own client profile enables loads as it would without TJ. No session starts in a repository you haven't [trusted](../sessions/README.md#trust-a-folder). A terminal Claude session also gets TJ's monitor plugin, which runs `tj watch` and holds no standards.
- **At their pins.** As the session starts, TJ reads the pins of the marketplace the project declares from GitHub and loads each selected plugin from a copy it downloads at its pin. A session that selects no plugin reads no marketplace and doesn't ask `gh` for a token.
- **Checked copies.** A copy that changed on disk is replaced from the pin, and a plugin that can't be had at its pin stops the start, naming it.
- **Skills to every agent.** Each plugin's skills reach every agent through the client's own skill list, as [how standards reach agents](#how-standards-reach-agents) says.

## Project selection

A project names the plugins it uses and never holds a commit. The marketplace it declares pins every plugin it lists, and TJ loads each at that pin.

- **The marketplace** is declared under `extraKnownMarketplaces` in Claude's `.claude/settings.json`, the only declaration TJ reads. Codex's own `marketplaces` table names it for a plain `codex`, without TJ.
- **The plugins** are enabled by their `<plugin>@<marketplace>` IDs, there and in Codex's `.codex/config.toml`. The two lists must match, unless Codex's enables no plugin of the marketplace: then Claude's serves both clients.
- **What a plugin needs** loads too, where its marketplace entry names it. A plain `codex` doesn't do that, so list those plugins in both files.

For a marketplace `acme` at `acme/marketplace`:

```json
{
  "extraKnownMarketplaces": {
    "acme": { "source": { "source": "github", "repo": "acme/marketplace" } }
  },
  "enabledPlugins": { "<plugin>@acme": true }
}
```

```toml
[marketplaces.acme]
source_type = "git"
source = "https://github.com/acme/marketplace.git"

[plugins."<plugin>@acme"]
enabled = true
```

Run `tj selection` in a checkout to see its selection.

### Which marketplace TJ pins

TJ pins one marketplace per session, from any owner: the declared one whose plugins the settings enable. It has no default.

| Case | What TJ does |
| --- | --- |
| A `github` source, or a `git` source at `https://github.com/` | Pins it, at the source's `ref`, or at the default branch where it names none |
| A source on another host, in a folder, or with a `path` of its own | Pins nothing. The client loads its plugins as its own settings say |
| Nothing declares the plugin's marketplace | The same, naming each plugin as the session starts |
| The marketplace's manifest gives another `name` than the declaration | Refuses the start |
| A declaration on GitHub that names no repository | Refuses the start |
| Plugins of two marketplaces declared on GitHub | Refuses the start, naming both |
| The same, where this branch moved from one to the other, so the checkout and your [personal layer](#personal-standards) enable plugins of only one | Pins that one |
| GitHub can't be reached | Uses the pins it last read of that repository and `ref`, and says so |

`tj review` takes the marketplace from the base branch alone, so neither a pull request nor your clone chooses the rules a change is reviewed against:

- Both can add plugins of that marketplace, and neither can drop one.
- A plugin either takes from another repository under the same marketplace name isn't applied.
- Where the base branch declares none, no plugin is applied.
- A base branch that uses two is refused, unless the pull request leaves only one of them.

### What a marketplace can pin

| An entry's source | Its pin |
| --- | --- |
| `url`, `git-subdir` or `github`, on GitHub, with a `sha` | That commit |
| A path in the marketplace's own repository | The marketplace commit TJ read |
| Any other: no `sha`, another host, or another kind such as `npm` | None |
| An entry that defines part of the plugin itself, such as its `hooks` or `skills`, or needs another marketplace's plugin | None |

- A plugin whose name isn't lowercase letters, digits and `-` has no pin either, and one your personal layer selects is treated as [another marketplace's](#personal-standards). Nor has a plugin that needs one of such a name.
- TJ names each selected plugin without a pin as the session starts, adds none of its always-on skills, and leaves it to the client, which loads it as its own settings say.
- A malformed entry, such as a `sha` that isn't a full commit, stops only a project that selects the plugin.
- TJ doesn't read what a plugin's own `plugin.json` needs, so a need only that file names has to be selected too.

### Whose hooks run

A repository chooses whose plugins load, and a plugin can run hooks, so no plugin loads before you [trust](../sessions/README.md#trust-a-folder) the repository. Codex then runs the hooks of TJ's copies without asking about each, except where nothing accepted into the repository names their marketplace:

- only the checked-out branch declares it where it is, and neither the default branch nor your personal layer does; or
- the clone doesn't record its remote's default branch, or records only that of a remote other than `origin` among several; or
- the clone has no remote, and its main worktree has no commit yet.

TJ says so as the session starts, and how to change it. The plugins still load, and Claude runs their hooks as it runs those in the branch's own `.claude/settings.json`.

## What a session loads

A session loads the plugins selected on the project's default branch, plus any the checkout's own branch added, so a session saved in an old worktree resumes with the current plugins. TJ only reads the worktree's files.

- The default branch is the one a remote's `HEAD` names (`origin`'s where several do) as last fetched, or the local branch when it already contains that commit. A repository without such a remote uses its main worktree's commit. A remote `HEAD` that names a missing branch is refused with the commands that repair it. TJ ignores the Git variables a hook or alias sets to name a repository, such as `GIT_DIR`, so the directory decides.
- A plugin that a branch removes stays selected until the removal is merged. This includes a removal that reached the checkout from a default branch newer than the last fetch.
- A marketplace declaration that a branch adds or changes applies on that branch. One it only inherited follows the default branch.
- When TJ can't read what the branch selected where it left the default branch, the session keeps every plugin the checkout names, and every marketplace it declares counts as the branch's own.

Codex enables only what a folder's settings name, so TJ passes the selection as `-c` settings to each Codex process that starts or resumes a session in a terminal. In an app, one Codex process can hold chats from several projects, so TJ puts the selection in the `config` of each request that starts, resumes or forks a thread, and takes the app's own choices for those plugins out of the request and the process's arguments. Two cases get no selection:

- A pull-request notice for a Codex session waits, pending, until TJ can check a Codex thread before waking it.
- Codex asks you to review a plugin's hooks only in a folder whose own settings enable the plugin.

Claude gets each plugin from TJ's copy with `--plugin-dir`, and TJ turns off, for that session only, every install of a plugin from the marketplace it pins, so an install in your profile never takes the place of the pin. Codex gets the copies TJ holds under its plugin cache, with every other plugin of that marketplace turned off. A plugin the marketplace gives no pin stays on, and so do other marketplaces' plugins.

A publisher's `SessionStart` hooks still run in both clients.

## How standards reach agents

Every agent a session starts works with the plugins TJ loaded, at their pins: the session itself and each [subagent](../lanes/README.md#a-subagent), which TJ runs as a client of its own. The clients' own subagent tools are off.

| What | How it reaches agents | Cost |
| --- | --- | --- |
| Every skill of a selected plugin | The client's own skill list: each skill's name and description, from the session's first request. An agent reads a skill's text when it uses the skill. | About 5,800 tokens for this repository's selection |
| An always-on skill's text | TJ's instructions, from the first request: Claude's system prompt, or Codex's developer instructions | Its text, which TJ adds once |
| The text of a skill that says when it loads | TJ's hook, before an agent first takes [such a step](#skills-before-a-step), or with the message that brings it | Its text, once for each agent that needs it |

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
  - Two skills of one plugin in folders of one name, when each is always on or [says when it loads](../skill-format/README.md).
- **What doesn't stop it.** A skill whose other keys TJ can't use is named as the session starts and covers nothing. One with none of the keys TJ reads is read only for its size: its file needn't be UTF-8, and its frontmatter needn't be YAML unless a line opens with `always-on:`. The clients read it as usual, and a description that merely says "always-on" marks nothing. Nor does a folder, link or `SKILL.md` that can't be read, which no client lists either.

In a terminal, Claude takes TJ's instructions in a file of the launch's, through `--append-system-prompt-file`. In an app, TJ adds them to the `appendSystemPrompt` of the message that initializes the chat, and to a Codex thread's `developerInstructions` as it opens. When the standards changed since a Codex chat last had them, its next turn carries the new text once. A subagent that Claude starts by itself, as a skill with `context: fork` has it do, gets the always-on texts alone, without TJ's own hints, through `--append-subagent-system-prompt-file`, which `claude --help` doesn't list. Claude Code 2.1.358 ignores it in a terminal session, where TJ starts [subagents](../lanes/README.md#a-subagent) itself, each with the full text.

Codex takes them in `developer_instructions`, after your own developer instructions and the launch's label.

### Skills before a step

A skill says what it covers, such as some files, a command or a phrase, in the [format](../skill-format/README.md) TJ reads from any publisher. TJ gives an agent its text before the first step it covers, or with the message that brings it. `tj selection` names each skill that says nothing of when it loads, which an agent has only by opening it.

A repository chooses what happens when an agent is about to take a step that such a skill covers and hasn't had the skill. Set it in `.tjentic/config.toml` and merge it: TJ reads it from the main branch of the repository the session was launched in, so a branch can't change it.

```toml
[gates.skills.unread]
mode = "warn"
```

| Value | What TJ does |
| --- | --- |
| `refuse`, the default | Stops the step before it runs and gives the agent the whole text of each skill. The same call, made again, goes through |
| `warn` | Lets it, and names the skills for the agent to open and check the step against |
| `off` | Lets it, and says nothing |

- **What a step is:** a call to edit, write or patch a file, a shell command, a tool of any server, or a plan Claude puts to you. A tool of TJ's or the app's that does what a command does counts as that command, such as `create_item` for `tj item create`.
- **What a message brings:** the skills whose phrase you typed in it, and those for a review where you start Claude's own with `/review`. Their text goes with the message, and nothing is stopped. Text you pasted, a handoff's task and another agent's message aren't searched.
- **Steps sent together:** every one that needs a skill is stopped until the agent has read it. The text comes once, and the others name where it is. Codex in a terminal doesn't say when its steps are answered, so there only the first is stopped.
- **What a shell command writes:** TJ reads the command without running it: its redirections, and what `tee`, `cp`, `mv`, `sed -i`, a patch or a script in the command writes. It leaves out a file only the running shell could name, and doesn't read less common forms, such as a patch another program prints, so only the commit catches their files. A write through a link to a file or folder counts under the link's name and its target's.
- **A script run by name:** TJ reads it as it reads a script in the command, where an agent of the launch saved it with a call TJ saw, or the same command saves it from a here-document or copies one of those. That covers `python3 edit.py`, Node, Ruby, Perl and shell scripts, `source` and `./edit`. It leaves out a program the agents didn't save, such as the project's own tools, and a script over 1 MiB. Inline code that writes a file counts as saving every path it names.
- **What a commit writes:** `git commit` counts as writing every file its repository has changed, staged or not, so a file written in a way TJ couldn't read is still caught before it is committed. To list the files, TJ runs no monitor, filter or other program that the repository's settings name.
- **Where a commit goes:** the folder the command runs it in. Where only the running shell could name that, the call's own folder stands for it.
- **A repository the same command starts:** one it clones, adds as a worktree or makes with `git init` in a new folder counts as having no changes. After `git init` in a folder that is already there, a commit is checked as if `git init` hadn't run.
- **A commit with `--git-dir` or `--work-tree`:** it is checked where the two name one checkout. With `--git-dir` alone, that is where the command runs in the checkout's root, since Git takes that folder as the work tree.
- **A repository apart from its files:** a commit to one, such as a home folder kept in `~/.dotfiles`, isn't checked, and `tj report` says so. TJ doesn't see a repository named by a variable such as `GIT_DIR`.
- **What an agent has had:** a skill whose text TJ gave it, with a step or a message, one it opened with Claude's `Skill` tool, and one whose `SKILL.md` a command of its named, once that command wasn't stopped. One a warning only named isn't, though TJ warns of it once. Each subagent has its own record, compacting a conversation clears that agent's, and each launch starts empty.
- **What it can't stop:** it catches mistakes. Turning off every hook in Claude's settings turns this one off too, and a `tj` that is missing or killed stops nothing.

TJ asks through a hook that each client runs before such a call:

- **Where it runs:** in a terminal and in an app's chat, given for that launch alone and beside your own hooks. A session with no skill gets no hook, unless the repository [refuses code nobody judged](../lanes/README.md#stop-code-on-a-designs-model).
- **Your messages:** the hook reads them, but for those in an app's Codex chat, which TJ reads outside Codex.
- **An app's own Codex hooks:** those it gives one chat run beside TJ's. Those it gives Codex's app-server as `-c` arguments don't run in a chat that gets TJ's.
- **What you see:** Claude notes in its screen that the hook ran after a compaction.

#### When TJ can't tell

Where the gate is `refuse`, a step whose skills TJ can't tell is stopped, and the refusal says what failed and how to go on. At `warn` it goes ahead with a warning, and at `off` with nothing. A failure never holds back a message. `tj report` lists each different one of a session.

| What failed | What TJ stops | How to go on |
| --- | --- | --- |
| A command isn't Bash it can read, a call isn't what the client says it sends, it can't tell what a commit holds, or it takes longer than 20 seconds | That call, once. A command or a commit goes ahead where the agent has every skill a step could need | Write it more plainly, or make the same call again |
| A skill's file is gone | That call, once. Another step the skill covers isn't stopped for it again | Make the same call again. `tj restart` brings the file back |
| The session's list of skills can't be read | Every step but a `tj` command, a tool of TJ's and opening a skill | `tj restart` writes it again. You can also open `claude` or `codex` itself, where TJ's hook doesn't run |
| The launch is over while its agent works on, as when an app closes a Codex chat in the middle of a turn | Nothing | Nothing to do |
| The record of what the agent has had can't be written, as on a full disk | Each step that needs a skill | Make room on the disk |
| The `[gates]` table can't be read | What `refuse` stops | Fix what `tj report` names |
| Which files a push or a review ships | Nothing. What it ships has no record, so [the merge is refused](#skills-before-a-merge) where that gate is `refuse` | Fix what `tj report` names, then run `tj review` again |

A record that can't be read starts again, so the agent gets its skills once more.

### Skills before a merge

The gate above asks only in a session TJ started, and only while its hook works. So TJ also keeps what each agent had when it shipped a file, and `tj review` asks for that record before a pull request can merge:

```toml
[gates.skills.unchecked]
mode = "refuse"
```

| Value | `git push` and `tj review` in a session | `tj review`, for a file with no such record |
| --- | --- | --- |
| `refuse` | Stopped, with the text of each skill the agent lacks and the files it has to check | Stops before any status, so GitHub refuses the merge |
| `warn`, the default | Go ahead, naming both | Lists the files, and reviews |
| `off` | Go ahead | Reviews |

1. **An agent ships a file when it runs `git push` or `tj review`** on a branch that changes it, against the default branch as the remote last had it. TJ asks only about content that has no record yet.
2. **The agent lacks** each skill such a file needs whose text it hasn't had, and each such file it hasn't written or committed since the file was last recorded. TJ tells it to check those files. The same call, made again, goes through, or is stopped for the next 100 where there are more.
3. **TJ records what the agent held:** the session's always-on skills and every skill it has had, for each of those files as the last commit holds it.
4. **`tj review` looks up each file the pull request adds or changes.** It passes when one agent held every always-on skill and every skill the file needs, of the plugins the review applies. Two agents that each held half don't make up for each other.

```text
$ tj review 12 --lane L4 --reason "a small fix"
tj: pull request https://github.com/acme/shop/pull/12 can't be reviewed yet: no agent holding their skills wrote or checked these files as they are now
- src/report.rs: nothing records this content
- docs/report/README.md: shipped without documentation:topic-page
In a session TJ started in this repository, fetch, check out 3f2a9c1 and run tj review there: TJ first gives that agent each skill it lacks and names the files to check. If that session is refused again, run tj restart to take the base branch's pins, and tj report if its hook keeps failing.
```

- **Which skills a file needs:** those that name its path, those for new files where the default branch didn't have it, and those for a text it gained. `tj skills for write` and `create` list the same ones. A command, a tool, a moment or a phrase leaves nothing in a file, so no merge asks for its skills.
- **What keeps a record valid:** the file's path and content. Merging the base branch in leaves it, and any edit to the file voids it. Content the base branch already holds needs none.
- **Whose work needs a session:** a pull request made outside a session TJ started, such as on GitHub, waits until an agent in one checks its head out and runs `tj review`.
- **Where the mode comes from:** the base branch, for `tj review`. For a pull request into another branch than the default one, the stricter of the two counts.
- **Turning the gate down is never held to it.** A pull request into the default branch that changes only this table is pushed and reviewed whatever is wrong with the gate, and its review comment says it wasn't held.
- **What refuses:** only a record that is missing, short of a skill or unreadable. Where TJ can't read the setting, a plugin or a skill, `tj review` says so and doesn't hold the pull request to that part.
- **What the records show:** that the text of each skill reached the agent, by the skill's name and not its version. Whether the agent followed it is for the review. They catch mistakes, not an agent that writes a record itself.
- **Where they are:** in `skills-checked/` in TJ's state folder, on the machine that shipped the file. One nobody uses is removed after 90 days.
- **What it can't see:** a compaction that neither of a client's two events reports leaves the agent's skills as had. A command that commits and pushes at once records the files from before its commit, and the `tj review` after it records them as committed.
- **Why a hook that doesn't run stops nothing:** a `tj` that is missing or killed would stop every edit and command, those that repair it too. Claude could be told to do that, and Codex couldn't. This gate catches what was written then.

### Skills after a compaction

Compacting a conversation drops the text of the skills its agent had. Each comes back in its own way:

| Skill | When the agent has its text again |
| --- | --- |
| Always on | At once, in the instructions |
| Names only files, commands, tools, `plan` or `report` | Before the next step it covers, or the next file it covers [is shipped](#skills-before-a-merge) |
| Any other that the agent had, such as one for new files, a text or a phrase, or one it opened | At once: TJ's hook gives it with the next request to the model |

- **What counts as opened:** with Claude's `Skill` tool, or by a command that names its `SKILL.md`. A skill the agent never had isn't given.
- **How long TJ remembers:** for 90 days after the conversation last got one, in TJ's state folder, so a conversation that is closed and resumed still gets its skills back.
- **A copy of a conversation:** one that `tj fork`, a handoff or an app makes starts with those of the original. One you make inside the client, with Claude's `/branch` or Codex's `/fork`, gets back only what it opens itself.
- **A subagent** that is compacted gets none back, since neither client tells its hook of that.

### Running sessions

A running session keeps the pins it started with. TJ reads the marketplace only as a session starts, so a pin that moves reaches the next session, or this one when `tj restart` or `tj recover` opens it again.

Codex keeps the instructions it opened a thread with in the thread's history. When an app resumes or forks a thread whose standards have changed since:

- **The next turn** brings the current text of the skills that are always on. Where none is any more, it says instead that the earlier ones no longer apply.
- **After a compaction** only the current text remains.
- **A thread that stayed open** gets the original text back from Codex with each compaction, so TJ gives the current one again after it.

A Codex thread that an app resumes while it is still open also gets the current [skills that cover a step](#skills-before-a-step):

- **From then on:** its steps are held to those skills. A new text of one the agent has had comes only after a compaction.
- **Without a hook:** a thread that opened when the session had no skill gets none of them until the app closes and reopens it, and `tj report` says so.

## Personal standards

A repository can adopt a personal standards plugin by selecting it the same way. Its rules then apply in that project. TJ adds no standards plugin of its own and turns off, for the session, a plugin of the marketplace it pins that only your native profile enables, so a plugin you want in every project is selected in each clone's personal layer, below.

One clone can also select plugins for you alone, in its personal layer: `tjentic/config.toml` in the clone's Git folder (`git rev-parse --git-common-dir`). Every worktree of the clone shares it, Git never commits it, and its other keys belong to other features.

```toml
plugins = ["<plugin>@acme"]

[marketplaces]
acme = "acme/marketplace"
```

- **`plugins`** lists plugins as `<name>@<marketplace>`. One of the marketplace TJ pins loads at its pin in both clients, as a project's does, and `tj review` applies it too.
- **`[marketplaces]`** declares a marketplace by its repository on GitHub, for this clone's sessions, such as in a repository that takes none of your files. It replaces the repository's declaration of the same name, and is read at the default branch.
- **A plugin from another marketplace** is named as the session starts, and TJ neither pins it nor reviews against it: the client loads it as its own settings say.
- **What stops the start, naming the file:** an entry that isn't one plugin of one marketplace, or a marketplace that isn't `owner/name`.

Each client that loads such a plugin lists its skills, and the session also gets its always-on skills' text and those of its skills that [cover a step](#skills-before-a-step), which TJ reads from where that client installed it:

| Client | Where TJ reads it | Until it is installed |
| --- | --- | --- |
| Claude | Its install at user scope, or at local or project scope anywhere in this repository | A session refuses to start, and says to run `claude plugin install <name>@<marketplace> --scope local` |
| Codex | The skills Codex says it loads, through its app-server's `skills/list` | A session gets none of its text, as Codex lists none of its skills; `codex plugin add <name>@<marketplace>` installs it |

Two plugins of one name, from different marketplaces, can't both have a skill of one name that is always on or covers a step, and the start is refused.

Projects using the older Markdown updater should remove its delimited section from their instruction files when adopting these plugins. Keep handwritten instructions around that section. The old `.tjentic/standards.toml` selected individual documents. The selected plugin delivers the instructions maintained by its publisher.
