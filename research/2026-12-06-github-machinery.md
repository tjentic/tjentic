# TJ Agents' GitHub machinery: keep, redesign or drop

A survey, on 6 December 2026, of the GitHub machinery TJ Agents built, piece by piece: what problem each piece solved, whether that problem is real, what already covers it, and a recommendation. Read it before designing anything in TJ that touches GitHub credentials, approvals, merging or repository settings.

| | |
| --- | --- |
| Date | 6 December 2026 |
| Question | Which of TJ Agents' GitHub pieces should TJentic keep, redesign or drop? |
| Method | TJ Agents' source and issues, read with `gh`; GitHub, CLI, NuGet, npm, Docker, Terraform and Renovate docs; the live settings of one project organisation |
| Status | **Draft, stopped early** on 6 Dec 2026: see [where this stopped](#5-where-this-stopped). Replace it with a newer survey rather than editing it once finished. |
| Item | [#70](https://github.com/tjentic/tjentic/issues/70) |

## In 30 seconds

- **Drop every piece of TJ Agents' GitHub machinery as TJ code.** GitHub, `gh` and each tool's own credential support cover almost all of it, and the rest belongs to a project's own setup, not the harness.
- **No new TJ design is needed.** What TJ should own is already planned: the merge tool and the `merge` grant (core step 3) and `tj approve` through TJ's own App ([#192](https://github.com/tjentic/tjentic/issues/192)).
- **Two gaps have no supported fix:** GitHub Packages accepts only classic tokens, so Renovate still needs a stored one; and no API grants a repository Actions access to a package, so a person clicks it.
- **One fact must be tested before `tj approve` relies on it:** whether a GitHub App's approval counts toward a ruleset's required reviews. GitHub's docs don't say.

**Key:** **O** = observed in the linked source; **I** = inference.

---

## 1. Piece by piece

| Piece | Problem it solved | Real? | Already covered by | Recommendation |
| --- | --- | --- | --- | --- |
| Credential broker: browser form, Git Credential Manager store, expiry checks | Tools need GitHub tokens; tokens expire silently | Yes: a dead NuGet token broke a work build ([github#89](https://github.com/tj-agents/github/issues/89)) **O**; a project's CI has restored no private package since a stored token expired **O** | `gh auth login`, whose default token doesn't expire, plus `gh auth refresh -s read:packages` **O** ([gh auth](https://cli.github.com/manual/gh_auth_refresh)) | **Drop.** No stored tokens, so nothing to expire or warn about |
| PATH wrappers for `git`, `gh`, `dotnet`, `npm`, `docker`, `az` | Hand each tool a token without the repository knowing how | Partly: the NuGet path was never used for real **O** ([github#82](https://github.com/tj-agents/github/pull/82)) | `gh auth setup-git` for git; each tool's own credential support for the rest (below) **O** | **Drop.** TJ never wraps `gh` or `git` ([vision](../VISION.md#6-what-tj-never-does)) |
| Pushing tokens into Actions secrets | CI needed tokens to read other repositories' packages | Yes: an empty secret failed every CI run for days ([core#99](https://github.com/tj-agents/core/pull/99)) **O** | The job's `GITHUB_TOKEN` with `packages: read`, once each package grants the repository Actions access **O** ([access control](https://docs.github.com/en/packages/learn-github-packages/configuring-a-packages-access-control-and-visibility)) | **Drop.** A rule in the `github-actions` plugin's `security` convention, as [#70](https://github.com/tjentic/tjentic/issues/70) records |
| Bot identity (`tomjseery-bot` App) and `gh` wrapper | A ruleset required one approval, and GitHub won't let an author approve their own pull request **O** ([docs](https://docs.github.com/en/pull-requests/collaborating-with-pull-requests/reviewing-changes-in-pull-requests/approving-a-pull-request-with-required-reviews)) | The requirement was TJ Agents' own: the bot approved whatever agents asked, so it added no independent check **I** | A ruleset with no required approval and required checks, as tjentic's own repositories have; later, TJ's own App posting the approvals you give ([#192](https://github.com/tjentic/tjentic/issues/192)) | **Drop**, as the [vision](../VISION.md#6-what-tj-never-does) already says |
| `.agents/repository.json` merge authority | Said where agents may merge | Yes | `merge = "agents"` in `.tjentic/config.toml` ([vision](../VISION.md#41-settings)); TJ reads it once the merge tool ships in core step 3 | **Redesigned already.** Until step 3, a repository grants it with a line in its `AGENTS.md`, as this repository does |
| Settings as code: ruleset and merge-policy presets, Terraform, a signed-in browser driver, HCP, Infisical | Keep rulesets and settings the same across many repositories | Yes, but the browser driver existed only because package Actions access has no API **O** | Terraform's `integrations/github` provider (rulesets, repository settings, secrets, environments) **O** ([provider](https://registry.terraform.io/providers/integrations/github)); `github/safe-settings` for organisations **O**; GitHub's ruleset REST API **O** | **Project infrastructure**, in the project's own Terraform if it wants settings as code. TJ only reads: its merge check refuses a repository whose ruleset requires no check ([core step 1](../designs/core.md#61-step-1-package-rulesets-merge-policy-and-ci)) |
| Package Actions access across a project's repositories | Each consuming repository must be allowed to read each package | Yes: restore fails with 403 until it is granted **O** | Only GitHub's web page; no REST or GraphQL API, and Terraform has no resource for it **O** ([REST packages](https://docs.github.com/en/rest/packages/packages)) | **Project infrastructure:** a person grants it once per package and repository, listed in the project's own setup docs. Don't automate a browser. |

---

## 2. Handing the `gh` token to each tool

Each tool has its own way to take a credential, so nothing needs to sit in front of it on PATH. GitHub Packages names only classic personal access tokens **O**; the `gh` OAuth token with `read:packages` very likely works too **I**, but nothing official confirms it for NuGet.

| Tool | Its own credential support | Source |
| --- | --- | --- |
| git | `gh auth setup-git` makes `gh` git's credential helper | **O** [gh auth setup-git](https://cli.github.com/manual/gh_auth_setup-git) |
| NuGet | The `NuGetPackageSourceCredentials_<source>` variable, or `%VAR%` in `nuget.config`'s `ClearTextPassword`, set from `gh auth token` | **O** [NuGet docs](https://learn.microsoft.com/en-us/nuget/consume-packages/consuming-packages-authenticated-feeds) |
| npm | `//npm.pkg.github.com/:_authToken=${TOKEN}` in `.npmrc` | **O** [npmrc](https://docs.npmjs.com/cli/v11/configuring-npm/npmrc) |
| Docker | `gh auth token \| docker login ghcr.io --password-stdin`, with an OS credential store | **O** [docker login](https://docs.docker.com/reference/cli/docker/login/) |
| Dependabot | Its own `GITHUB_TOKEN`, once the package grants Actions access; no stored token | **O** [Dependabot](https://docs.github.com/en/code-security/dependabot/working-with-dependabot/configuring-access-to-private-registries-for-dependabot) |
| Renovate | Still a stored read-only classic token for GitHub Packages; its app-token route is experimental again | **O** [Renovate](https://docs.renovatebot.com/getting-started/private-packages/) |

GitHub App installation tokens can't authenticate to GitHub Packages **O** ([community](https://github.com/orgs/community/discussions/24636)). `gh` will later make short-lived, self-refreshing tokens the default, so a tool should read `gh auth token` each time rather than keep a copy **O** ([changelog](https://blog.github.com/changelog/2026-10-21-github-cli-opt-in-to-expiring-auto-refreshing-oauth-tokens/)).

Who owns this: the rule ("no stored personal tokens; hand the `gh` token to each tool through its own support") is a convention for the `github` plugin, as [#70](https://github.com/tjentic/tjentic/issues/70) records. The script that sets a repository's variables belongs to that repository's own setup script. Neither is TJ's: it changes how a developer's tools sign in, not how an agent runs.

---

## 3. GitHub plan limits that decide where agents can merge

| Feature | GitHub Free (personal account or organisation) | Source |
| --- | --- | --- |
| Repository rulesets | Public repositories only | **O** [rulesets](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-rulesets/about-rulesets) |
| Organisation rulesets | None: Team or Enterprise | **O** same page |
| Auto-merge | Same split as rulesets | **O** [auto-merge](https://docs.github.com/en/pull-requests/collaborating-with-pull-requests/incorporating-changes-from-a-pull-request/automatically-merging-a-pull-request) |
| Environments in private repositories | None: Pro, Team or Enterprise | **O** [environments](https://docs.github.com/en/actions/managing-workflow-runs-and-deployments/managing-deployments/managing-environments-for-deployment) |
| `gh ruleset` | `list`, `view` and `check` only; write with `gh api` and the REST endpoints | **O** [gh ruleset](https://cli.github.com/manual/gh_ruleset) |

So a private repository on a free plan has no required checks, and TJ's merge check refuses it: a person merges there, as the [core design](../designs/core.md#61-step-1-package-rulesets-merge-policy-and-ci) already says for tjentic's own private repositories.

---

## 4. What TJ should own, and acceptance cases for it

Nothing new. These cases come from this survey, for the steps that already own the work:

| Case | For |
| --- | --- |
| A GitHub App's approval at the exact head satisfies a ruleset's `required_approving_review_count`, tested on a disposable repository, with the App permissions it needs recorded. GitHub's docs are silent, and one report says the App needs `contents: write` **O** ([report](https://github.com/nateinaction/factory/issues/18)) | [#192](https://github.com/tjentic/tjentic/issues/192), `tj approve` |
| TJ's merge tool refuses to merge with an administrator's bypass (`gh pr merge --admin`), even where your login could | Core step 3, merge tool |
| TJ's merge check reads any repository's ruleset, not only tjentic's: "Rulesets hold" today checks one organisation only | Core step 3, merge tool |

---

## 5. Where this stopped

Stopped early on 6 Dec 2026, when work on TJentic paused.

- [x] The credential broker, from TJ Agents' source and issues
- [x] GitHub, `gh` and tool docs for each piece
- [x] One project organisation's live state: its public repositories' rulesets require one approval and admins may bypass; its private repositories have none
- [ ] **Not finished:** the bot identity, `tj approve`, `.agents/repository.json` values and the settings-as-code tools, read from TJ Agents' own source and issues. The table above takes their facts from TJentic's own records ([sources](../plans/migration/SOURCES.md)) and the vision, not yet from the source. Next: read `tj-agents/personal`, `tj-agents/github`'s `configuration/` and `tj-agents/github-actions`' merge-policy presets, pinned to commits, before the organisation is deleted
- [ ] **Not finished:** whether the `tomjseery-bot` App is still installed anywhere, and on which accounts
- [ ] An independent review of this page

Sources, read 6 Dec 2026: [prior-art survey](https://github.com/tjentic/tjentic/blob/866ef2722f12eff572381bee0f1fa362ab9bf551/research/2026-12-05-prior-art.md) ([PR #453](https://github.com/tjentic/tjentic/pull/453)); TJ Agents' credential broker at [`tj-agents/github@8bf21b7`](https://github.com/tj-agents/github/tree/8bf21b71ec4ef942c3a6c9ad40e46f1e81f23927/.agents/github/runtime/gate/credentials) and its [`access` skill](https://github.com/tj-agents/github/blob/8bf21b71ec4ef942c3a6c9ad40e46f1e81f23927/.agents/github/utility/access/SKILL.md); the vendor pages linked above.
