# Set up contributor plugins

In a checkout that selects contributor plugins, run these commands inside a Claude or Codex session. TJ uses the session’s host. To add a selection to a project, see [Project selection](#project-selection).

```sh
tj plugins update
tj plugins check
```

From a plain shell, add `--host claude` or `--host codex` to each command. Use `--dry-run` with `update` to see the selected plugin IDs and the marketplace each comes from. A real `update` prints the commit that marketplace pins for each one. In Codex, review the plugin commands through the native hook trust prompt or `/hooks`. Start a new session or resume the intended one after installation.

## Project selection

A project names the plugins it uses and never holds a commit. It declares a marketplace under `marketplaces` in Codex (`.codex/config.toml`) or `extraKnownMarketplaces` in Claude (`.claude/settings.json`), then enables each `plugin@marketplace` ID in the same file. The marketplace pins the commit of every plugin it lists, and TJ requires the installed plugin to match that pin.

Every plugin the tjentic organization publishes comes from one marketplace, [tjentic/marketplace](https://github.com/tjentic/marketplace). Its plugins are named `<plugin>@tjentic`. This repository selects `agent`, `diesel`, `python` and `rust` from it. Claude installs the plugins a plugin needs, but Codex doesn't, so both settings files list `rust` beside `diesel`.

```json
{
  "extraKnownMarketplaces": {
    "tjentic": { "source": { "source": "github", "repo": "tjentic/marketplace" } }
  },
  "enabledPlugins": { "python@tjentic": true }
}
```

```toml
[marketplaces.tjentic]
source_type = "git"
source = "https://github.com/tjentic/marketplace.git"

[plugins."python@tjentic"]
enabled = true
```

To use another publisher's marketplace, declare its source the same way and enable its IDs. The publisher chooses which of its skills are conventions. A project with several marketplaces can select a different publisher than another project in the same host profile. Run `tj plugins update --dry-run` in either checkout to see its selection. If the host profile already provides a Git-backed marketplace, the project can simply enable its plugin ID, and TJ uses the pins that marketplace has in that profile.

## What a session loads

A session loads the plugins selected on the project's default branch, plus any the checkout's own branch added, so a session saved in an old worktree resumes with the current plugins. TJ only reads the worktree's files.

- The default branch is the one a remote's `HEAD` names (`origin`'s where several do) as last fetched, or the local branch when it already contains that commit. A repository without such a remote uses its main worktree's commit. A remote `HEAD` that names a missing branch is refused with the commands that repair it. TJ ignores the Git variables a hook or alias sets to name a repository, such as `GIT_DIR`, so the directory decides.
- A plugin that a branch removes stays selected until the removal is merged. This includes a removal that reached the checkout from a default branch newer than the last fetch.
- A marketplace declaration that a branch changes applies on that branch. A relative local marketplace that the checkout doesn't declare is read from the main worktree.
- When TJ can't read what the branch selected where it left the default branch, the session keeps every plugin the checkout names. The checkout's marketplace declaration then applies only to a marketplace it takes a plugin from that the default branch doesn't.
- A [replaced marketplace](#replaced-marketplaces) is never selected.

Codex enables only what a folder's settings name, so TJ passes the selection as `-c` settings to each Codex process that starts or resumes a session. It does so only in a folder Codex trusts, directly or through the repository's main worktree. Two cases get no selection:

- A pull-request wake resumes its thread in Codex's shared daemon. TJ holds the wake while the folder's own plugin or marketplace settings differ from the selection. The refusal, in `runtime.log` when the background runtime runs the wake, names the settings to change in that checkout to receive it.
- Codex asks you to review a plugin's hooks only in a folder whose own settings enable the plugin.

Claude applies a local or project install to a repository's linked worktrees, though not between a submodule or separate Git directory's main checkout and its worktrees. It loads the first install it lists. TJ checks that copy, and `tj plugins update` updates it from any worktree. When an update isn't enough and every install is local, it reinstalls each where it was; when a user or project install is in the way, it names the command that removes it. For a plugin source without a pin, it compares the installed commit with the publisher's. Claude also keeps loading an installed plugin that an old checkout's settings still enable.

A Claude session that `tj claude` or `tj handoff` starts or resumes also has the text of every selected plugin's conventions, its `skills/conventions/`, in its system prompt from the first request. Claude's own subagents don't get that text. `tj` writes that text to a file named by its SHA-256 in `tjentic/conventions/` under the state folder, because a selection can pass Linux's 128 KiB limit on one argument, and never removes it: a handoff's recipient starts in another process. Only the plugins the settings or the clone's [personal layer](#personal-standards) enable add conventions: one that Claude loads as another's dependency adds none until the project lists it. Two selected plugins of one name, from different marketplaces, can't both have a convention of one name, and the launch is refused. A publisher's `SessionStart` hooks still run in both clients. A Codex session gets no convention text, so its agent sees each convention only by opening its skill, and `tj` says so when it opens one in a project that selects plugins.

## Replaced marketplaces

`tj plugins update` also removes the plugins and marketplaces that the central marketplace replaced: `tjentic-project`, `tjentic-rust`, `tjentic-python` and `tjentic-learning`. It removes them for both hosts at every scope, because Claude loads the first install record it finds for a plugin and a stale one would shadow the new one. It touches nothing else.

## Personal standards

A repository can adopt a personal standards plugin by selecting it the same way. Its rules then apply in that project. An individual can also enable a plugin in their own native profile. That is an account-level choice and may affect other projects using the same profile. [Personal standards plugin](https://github.com/tjentic/personal-standards)

One clone can also select plugins for you alone, in its personal layer: `plugins = ["<name>@<marketplace>"]` in `tjentic/config.toml` in the clone's Git folder (`git rev-parse --git-common-dir`). Every worktree of the clone shares it, Git never commits it, and its other keys belong to other features. Claude loads such a plugin only once it is installed at local scope in that clone, from a marketplace Claude already knows, which `claude plugin marketplace add` fetches with your own Git login. A Claude session that `tj` starts then gets the plugin's conventions beside the project's, and refuses to start until it is installed. `tj plugins update --host claude` refreshes its marketplace from where Claude fetched it and installs it, and `tj plugins check --host claude` checks the install. A marketplace only personal plugins use comes from Claude's own registration, so no branch redirects it. One the project also selects from follows the project's declaration, branch included, because Claude keeps one source per marketplace name. `tj plugins update` refreshes each marketplace Claude registered that no project declares; if that fails, it says so and carries on with the copy Claude has. `tj-listener selection` names such a plugin without a pin. A plugin from a [replaced marketplace](#replaced-marketplaces) there is refused. `tj review` reviews against the project's selection alone. Codex sessions don't load personal plugins, because Codex has no setting for one clone, and `tj codex` and `tj plugins --host codex` say so. A personal layer TJ can't read stops a Claude session, naming the file, but not a Codex one, which never uses it; Codex then gives no notice.

Projects using the older Markdown updater should remove its delimited section from their instruction files when adopting these plugins. Keep handwritten instructions around that section. The old `.tjentic/standards.toml` selected individual documents. The selected plugin delivers the instructions maintained by its publisher.
