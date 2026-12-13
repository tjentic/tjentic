# Set up contributor plugins

A project selects its contributor plugins in its own settings, and every `tj claude` or `tj codex` session loads them. Nothing needs installing or updating by hand. Run `tj selection` to see what this project's sessions load and the commit each is pinned to.

- **What loads.** TJ loads what the project and your clone's [personal layer](#personal-standards) select, and adds no standards plugin of its own: where neither selects one, a session gets none, and a Codex session in a folder Codex doesn't trust gets none from either. A Claude session still gets TJ's monitor plugin, which runs `tj watch` and holds no standards.
- **At their pins.** As the session starts, TJ reads the pins of the marketplace the project declares from GitHub and loads each selected plugin from a copy it downloads at its pin. A session that selects no plugin reads no marketplace and doesn't ask `gh` for a token.
- **Checked copies.** A copy that changed on disk is replaced from the pin, and a plugin that can't be had at its pin stops the start, naming it.
- **Conventions once.** Each plugin's conventions go into the session's instructions once.

## Project selection

A project names the plugins it uses and never holds a commit. It declares a marketplace under `marketplaces` in Codex (`.codex/config.toml`) or `extraKnownMarketplaces` in Claude (`.claude/settings.json`), then enables each `plugin@marketplace` ID in the same file. The marketplace pins the commit of every plugin it lists, and TJ requires the installed plugin to match that pin.

TJ pins one marketplace per project: the one on GitHub that `.claude/settings.json` declares under `extraKnownMarketplaces`, with a `github` source or a `git` source at `https://github.com/`, and whose plugins the project enables. Any owner's marketplace works; its manifest's `name` must be the name the settings declare it under. Claude installs the plugins a plugin needs, but Codex doesn't, so a project lists, in both settings files, each plugin a selected plugin needs. For a marketplace `acme` at `acme/marketplace`:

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

- A plugin of any other marketplace is left out and named as the session starts: the client loads it as its own settings say.
- Settings that enable plugins of two marketplaces declared on GitHub stop the start, naming both.
- A project that declares no marketplace on GitHub gets no pinned plugin, and TJ reads no marketplace for it.
- TJ keeps the last read of each marketplace, by repository, and uses it when GitHub can't be reached, saying so.

Run `tj selection` in a checkout to see its selection.

## What a session loads

A session loads the plugins selected on the project's default branch, plus any the checkout's own branch added, so a session saved in an old worktree resumes with the current plugins. TJ only reads the worktree's files.

- The default branch is the one a remote's `HEAD` names (`origin`'s where several do) as last fetched, or the local branch when it already contains that commit. A repository without such a remote uses its main worktree's commit. A remote `HEAD` that names a missing branch is refused with the commands that repair it. TJ ignores the Git variables a hook or alias sets to name a repository, such as `GIT_DIR`, so the directory decides.
- A plugin that a branch removes stays selected until the removal is merged. This includes a removal that reached the checkout from a default branch newer than the last fetch.
- A marketplace declaration that a branch changes applies on that branch. A relative local marketplace that the checkout doesn't declare is read from the main worktree.
- When TJ can't read what the branch selected where it left the default branch, the session keeps every plugin the checkout names. The checkout's marketplace declaration then applies only to a marketplace it takes a plugin from that the default branch doesn't.

Codex enables only what a folder's settings name, so TJ passes the selection as `-c` settings to each Codex process that starts or resumes a session. It does so only in a folder Codex trusts, directly or through the repository's main worktree. Two cases get no selection:

- A pull-request notice for a Codex session waits, pending, until TJ can check a Codex thread before waking it.
- Codex asks you to review a plugin's hooks only in a folder whose own settings enable the plugin.

Claude gets each plugin from TJ's copy with `--plugin-dir`, and TJ turns off, for that session only, every install of a plugin from the marketplace it pins, so an install in your profile never takes the place of the pin. Codex gets the copies TJ holds under its plugin cache, with every other copy of TJ's plugins turned off.

Each plugin's conventions, its `skills/conventions/`, reach the session from its first request: Claude's in its system prompt, through a file in the launch's own folder, and Codex's in its developer instructions. Claude's own subagents don't get them. A convention whose folder name is empty or holds a space, a quote, `<`, `>` or `:` can't be named in its tag, and stops the start. A publisher's `SessionStart` hooks still run in both clients.

## Personal standards

A repository can adopt a personal standards plugin by selecting it the same way. Its rules then apply in that project. TJ adds no standards plugin of its own and turns off, for the session, a plugin of the marketplace it pins that your native profile enables, so a plugin you want in every project is selected in each clone's personal layer, below.

One clone can also select plugins for you alone, in its personal layer: `plugins = ["<name>@<marketplace>"]` in `tjentic/config.toml` in the clone's Git folder (`git rev-parse --git-common-dir`). Every worktree of the clone shares it, Git never commits it, and its other keys belong to other features. A plugin there of the marketplace TJ pins loads at its pin in both clients, as a project's does, and `tj review` applies it too. In a repository that declares no marketplace, such as one that takes none of your files, the personal layer can declare one, by its name and GitHub repository; a declaration there wins over the repository's of the same name:

```toml
plugins = ["<plugin>@acme"]

[marketplaces]
acme = "acme/marketplace"
```

 A plugin from another marketplace is named as the session starts, and TJ neither pins it nor reviews against it: the client loads it as its own settings say. A Claude session also gets its conventions, read from where Claude installed it: at user scope, or at local or project scope anywhere in this repository. Install it with `claude plugin install <name>@<marketplace> --scope local`, from a marketplace Claude already knows; until then a Claude session refuses to start and says so. Two plugins of one name, from different marketplaces, can't both have a convention of one name, and the start is refused. A Codex session gets none of its conventions. An entry that isn't one plugin of one marketplace, or a marketplace declared by something that isn't `owner/name`, stops the start, naming the file.

Projects using the older Markdown updater should remove its delimited section from their instruction files when adopting these plugins. Keep handwritten instructions around that section. The old `.tjentic/standards.toml` selected individual documents. The selected plugin delivers the instructions maintained by its publisher.
