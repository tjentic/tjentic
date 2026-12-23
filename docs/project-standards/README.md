# Set up contributor plugins

A project selects its contributor plugins in its own settings, and every `tj claude` or `tj codex` session loads them. Nothing needs installing or updating by hand. Run `tj selection` to see what this project's sessions load and the commit each is pinned to.

- **What loads.** TJ loads what the project and your clone's [personal layer](#personal-standards) select, and adds no standards plugin of its own: where neither selects one, a session gets none, and a Codex session in a folder Codex doesn't trust gets none from either. A Claude session still gets TJ's monitor plugin, which runs `tj watch` and holds no standards.
- **At their pins.** As the session starts, TJ reads the pins of the marketplace the project declares from GitHub and loads each selected plugin from a copy it downloads at its pin. A session that selects no plugin reads no marketplace and doesn't ask `gh` for a token.
- **Checked copies.** A copy that changed on disk is replaced from the pin, and a plugin that can't be had at its pin stops the start, naming it.
- **Skills to every agent.** Each plugin's skills reach every agent through the client's own skill list, as [how standards reach agents](#how-standards-reach-agents) says.

## Project selection

A project names the plugins it uses and never holds a commit: its marketplace pins every plugin it lists, and TJ loads each at that pin.

- **The marketplace** is declared under `extraKnownMarketplaces` in Claude's `.claude/settings.json`, the only declaration TJ reads. Codex's own `marketplaces` table names the same repository for a plain `codex`, without TJ.
- **The plugins** are enabled by their `plugin@marketplace` IDs there and in Codex's `.codex/config.toml`. The two lists must match, unless the repository has no Codex file or its file names no plugin of the marketplace, on or off: then Claude's list serves both clients.

TJ pins one marketplace per project, from any owner: the one `.claude/settings.json` declares under `extraKnownMarketplaces` and whose plugins the project enables.

- **Where it is.** On GitHub, as a `github` source or a `git` source at `https://github.com/`. TJ reads it at the source's `ref`, or at the default branch where it names none.
- **Its name.** Its manifest's `name` must be the name the settings declare it under.
- **What a plugin needs.** TJ also loads the plugins a plugin needs, which its marketplace entry or its own manifest names. A plain `codex`, without TJ, doesn't, so a project lists those in both settings files.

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

- A plugin of any other marketplace is left out and named as the session starts: the client loads it as its own settings say. That includes a marketplace on another host, in a folder, or with its manifest at a `path` of its own.
- Settings that enable plugins of two marketplaces declared on GitHub stop the start, naming both. Where the project's files aren't yours to change, declare the one to pin, alone, in your clone's [personal layer](#personal-standards). That settles your sessions only: `tj review` refuses such a repository, except for a pull request whose settings leave at most one of them.
- A project that declares no marketplace on GitHub gets no pinned plugin, and TJ reads no marketplace for it.
- A declaration that names no repository stops only a project that enables a plugin of it.
- TJ keeps the last read of each marketplace, by repository and `ref`, and uses it when GitHub can't be reached, saying so.

Run `tj selection` in a checkout to see its selection. It downloads the pinned plugins if TJ doesn't hold them yet, since a plugin's own manifest can name more that it needs.

### What a marketplace can pin

| An entry's source | Its pin |
| --- | --- |
| `url`, `git-subdir` or `github`, on GitHub, with a `sha` | That commit |
| A path in the marketplace's own repository, under the manifest's `metadata.pluginRoot` if it has one | The marketplace commit TJ read |
| Any other: no `sha`, another host, or another kind such as `npm` | None |
| An entry that defines part of the plugin itself, with `strict: false` or components such as `hooks` or `skills`, which TJ's copy would lack | None |
| An entry that needs a plugin of another marketplace | None |

A plugin's own `.claude-plugin/plugin.json` can cost it the pin too:

| Its `plugin.json` | In Claude | In Codex and `tj review` |
| --- | --- | --- |
| Gives another name than the marketplace lists, or none | No pin, since Claude would name TJ's copy after its folder | Its pin |
| Needs a plugin of another marketplace | No pin | Its pin. TJ names the plugin it needs, which a session has only where Codex's own settings enable it and a review never applies |
| Can't be read | No pin | The start or review stops, since what the plugin needs would go missing |

TJ names each selected plugin without a pin as the session starts, and leaves it to the client:

- The client loads it as its own settings say, so TJ adds none of its always-on skills.
- The plugins its marketplace entry needs are left to the client with it. One that a pinned plugin needs too stays pinned, and TJ's copy serves both.
- TJ doesn't download it, so a need that only its own `plugin.json` names goes unseen. Select the needed plugin too: otherwise TJ turns that off with the rest of the marketplace, and Claude refuses the plugin that needs it.
- A pinned plugin that needs it loads in Claude only where you have it installed and on.

TJ copies a symbolic link in a plugin as what it points to, anywhere in the plugin's repository, and leaves out one that points outside it, as Claude does when it installs a plugin. A plugin whose copy would hold more than 1 GiB is refused.

A malformed entry, such as a `sha` that isn't a full commit or a path outside its repository, stops the start of a project that selects the plugin, and of no other.

### Trust

A repository chooses whose plugins load, and a plugin can run hooks, so nothing loads before you trust the folder:

- **Claude** asks on its own screen, on a resume too, and runs no hook before you say yes, those of TJ's copies included. In a folder you trust, it runs the hooks of whatever branch is checked out, as it does those in the branch's own `.claude/settings.json` without TJ.
- **Codex** gets no plugin of the repository's until you trust the folder, in Codex or when TJ asks. TJ then trusts the hooks of its own copies, so Codex doesn't ask about each.
- **A marketplace only your branch declares** isn't covered by trust in the repository, since anyone can write a branch. In Codex its plugins load, but TJ doesn't trust their hooks, so they don't run until the default branch declares the marketplace there. Your personal layer can declare it instead, unless the branch's declaration names a `ref`, which the personal layer can't.
- **A clone that doesn't record its remote's default branch** is treated the same in Codex, since TJ can't tell what that branch declares. `git remote set-head <remote> --auto` records it. With several remotes only `origin`'s record counts for this, since another may be anyone's fork, so name the main one that: `git remote rename <remote> origin`. TJ says which applies as the session starts.

## What a session loads

A session loads the plugins selected on the project's default branch, plus any the checkout's own branch added, so a session saved in an old worktree resumes with the current plugins. TJ only reads the worktree's files.

- The default branch is the one a remote's `HEAD` names (`origin`'s where several do) as last fetched, or the local branch when it already contains that commit. A repository without such a remote uses its main worktree's commit. A remote `HEAD` that names a missing branch is refused with the commands that repair it. TJ ignores the Git variables a hook or alias sets to name a repository, such as `GIT_DIR`, so the directory decides.
- A plugin that a branch removes stays selected until the removal is merged. This includes a removal that reached the checkout from a default branch newer than the last fetch.
- A marketplace declaration that a branch adds or changes applies on that branch, one that moves it off GitHub included, and one the branch only inherited follows the default branch. A branch that moves its plugins to another marketplace it declares loads that one's. A marketplace only your personal plugins use is never taken from a declaration the branch added or changed, its `ref` included.
- `tj review` takes the marketplace from the base branch instead, so a pull request can't choose the rules it is reviewed against. Where the base branch uses none, your clone's personal layer names it, or else the marketplace the base branch declares and the change first uses applies. A plugin that the pull request or your clone takes from another repository under the same marketplace name isn't applied.
- When TJ can't read what the branch selected where it left the default branch, the session keeps every plugin the checkout names, and every marketplace it declares counts as the branch's own.

Codex enables only what a folder's settings name, so TJ passes the selection as `-c` settings to each Codex process that starts or resumes a session. It does so only in a folder Codex trusts, directly or through the repository's main worktree. Two cases get no selection:

- A pull-request notice for a Codex session waits, pending, until TJ can check a Codex thread before waking it.
- Codex asks you to review a plugin's hooks only in a folder whose own settings enable the plugin.

Claude gets each plugin from TJ's copy with `--plugin-dir`, and Codex from the copies TJ holds under its plugin cache. So that an install of yours never takes the place of a pin, TJ turns off these in both clients, for that session only:

- Every plugin of the marketplace the repository pins, wherever your settings enable it, `.claude/settings.local.json` included. Those the marketplace gives no pin, and what their entries need, stay on. The repository and your clone's personal layer alone select that marketplace's plugins.
- A plugin an old branch still enables after the default branch dropped it, unless your own settings enable it too. The start names each. In a clone that doesn't record its remote's default branch, TJ can't tell, so each stays on.

Plugins of every other marketplace stay as your own settings have them, in every repository.

A publisher's `SessionStart` hooks still run in both clients.

## How standards reach agents

Every agent a session starts works with the plugins TJ loaded, at their pins: the session itself, each Claude subagent, and each Codex child thread.

| What | How it reaches agents | Cost |
| --- | --- | --- |
| Every skill of a selected plugin | The client's own skill list: each skill's name and description, from the session's first request. An agent reads a skill's text when it uses the skill. | About 5,800 tokens for this repository's selection |
| An always-on skill's text | TJ's instructions, from the first request: Claude's system prompt and each subagent's, and Codex's developer instructions, which its child threads inherit | Its text, which TJ adds once |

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
  - Two always-on skills of one plugin in folders of one name.
- **What doesn't stop it.** A skill that isn't marked always-on is read only for its size: its file needn't be UTF-8, and its frontmatter needn't be YAML unless a line opens with `always-on:`. The clients read it as usual, and a description that merely says "always-on" marks nothing. Nor does a folder, link or `SKILL.md` that can't be read, which no client lists either.

Claude takes TJ's instructions in a file of the launch's, through `--append-system-prompt-file`. A subagent gets the always-on texts alone, without TJ's handoff hint, through `--append-subagent-system-prompt-file`, which `claude --help` doesn't list.

Codex takes them in `developer_instructions`, after your own developer instructions and the launch's label.

### Running sessions

A running session keeps the pins it started with. TJ reads the marketplace only as a session starts, so a pin that moves reaches the next session, or this one when `tj recover` reopens it. A reopened Codex thread keeps its first always-on text until its next compaction.

## Personal standards

A repository can adopt a personal standards plugin by selecting it the same way. Its rules then apply in that project.

TJ adds no standards plugin of its own, and turns off those your own profile enables from the marketplace the repository pins, as [above](#what-a-session-loads). A plugin you want in every project is selected in each clone's personal layer: `tjentic/config.toml` in the clone's Git folder (`git rev-parse --git-common-dir`). Every worktree of the clone shares it, and Git never commits it. Its other keys belong to other features.

- **`plugins = ["<name>@<marketplace>"]`** selects plugins for you alone. One of the marketplace TJ pins loads at its pin in both clients, as a project's does, and `tj review` applies it too.
- **`[marketplaces]`** declares a marketplace by its name and GitHub repository, for a repository that declares none, such as one that takes none of your files.
- **Declared twice,** your personal layer wins over the repository's marketplace of the same name, in your sessions but not in a review.
- **No `ref`** can be written there. One that names the repository's own marketplace keeps the `ref` the repository reads it at.

```toml
plugins = ["<plugin>@acme"]

[marketplaces]
acme = "acme/marketplace"
```

A plugin from another marketplace is named as the session starts, and TJ neither pins it nor reviews against it: the client loads it as its own settings say.

Each of these stops the start, naming the file:

- an entry that isn't one plugin of one marketplace;
- a marketplace declared by something that isn't `owner/name`;
- a plugin of a second marketplace declared here, beside the one TJ pins.

Each client that loads such a plugin lists its skills, and the session also gets its always-on skills' text, which TJ reads from where that client installed it:

| Client | Where TJ reads it | Until it is installed |
| --- | --- | --- |
| Claude | Its install at user scope, or at local or project scope anywhere in this repository | A session refuses to start, and says how to have TJ pin it, by declaring its marketplace under `[marketplaces]`, or how to install it in Claude |
| Codex | The skills Codex says it loads, through its app-server's `skills/list` | A session gets none of its text, as Codex lists none of its skills; `codex plugin add <name>@<marketplace>` installs it |

Two plugins of one name, from different marketplaces, can't both have an always-on skill of one name, and the start is refused.

Projects using the older Markdown updater should remove its delimited section from their instruction files when adopting these plugins. Keep handwritten instructions around that section. The old `.tjentic/standards.toml` selected individual documents. The selected plugin delivers the instructions maintained by its publisher.
