# Set up contributor plugins

In a checkout that selects contributor plugins, run these commands inside a Claude or Codex session. TJ uses the session’s host. To add a selection to a project, see [Project selection](#project-selection).

```sh
tj plugins update
tj plugins check
```

From a plain shell, add `--host claude` or `--host codex` to each command. Use `--dry-run` with `update` to see the selected plugin IDs and the marketplace each comes from. A real `update` prints the commit that marketplace pins for each one. In Codex, review the plugin commands through the native hook trust prompt or `/hooks`. Start a new session or resume the intended one after installation. A standards publisher supplies its session instructions through its native `SessionStart` hooks.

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

To use another publisher's marketplace, declare its source the same way and enable its IDs. The publisher chooses which instructions its native `SessionStart` hook delivers. TJ checks the selection for the checkout where the session opens, including linked worktrees. A project with several marketplaces can select a different publisher than another project in the same host profile. Run `tj plugins update --dry-run` in either checkout to see its selection. If the host profile already provides a Git-backed marketplace, the project can simply enable its plugin ID, and TJ uses the pins that marketplace has in that profile.

`tj plugins update` also removes the plugins and marketplaces that the central marketplace replaced: `tjentic-project`, `tjentic-rust`, `tjentic-python` and `tjentic-learning`. It removes them for both hosts at every scope, because Claude loads the first install record it finds for a plugin and a stale one would shadow the new one. It touches nothing else.

## Personal standards

A repository can adopt a personal standards plugin by selecting it the same way. Its rules then apply in that project. An individual can also enable a plugin in their own native profile. That is an account-level choice and may affect other projects using the same profile. TJ’s project check covers project-selected plugins. The migration plan tracks explicit private, user- or task-scoped policy separately. [Personal standards plugin](https://github.com/tjentic/personal-standards)

Projects using the older Markdown updater should remove its delimited section from their instruction files when adopting these plugins. Keep handwritten instructions around that section. The old `.tjentic/standards.toml` selected individual documents. The selected plugin delivers the instructions maintained by its publisher.
