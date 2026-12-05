# Typed, structured and linked work items: design

| Fact | Value |
| --- | --- |
| Status | Proposed, 4 Dec 2026 |
| Level | Full: it reshapes the Rust core's item types and TJ's store schema, plugin publishers write the shape format it reads (B2), and it adds a right to change existing items (B5) |
| Requirements | [requirements.md](requirements.md), Proposed. Tommy accepts them before this page; this page doesn't repeat them. |
| Item | [#317](https://github.com/tjentic/tjentic/issues/317) |
| Follows | [Core design §3.7](../core.md#37-tjs-tools-and-errors), whose one `create_item` row becomes the four item tools below, each with a fixed schema; [the review gate](../review-gate/design.md), whose filed findings become a typed item; [the Rust-only design](../rust-only/design.md), after whose switch this is built, with `tj mcp` serving the tools and its store holding the requests; the [configuration convention](https://github.com/tjentic/dev-standards/blob/main/plugins/dev/skills/conventions/configuration/SKILL.md), which that switch applies to `.tjentic/` |
| Code read | `main` at `f2ac792`, 4 Dec 2026; the designs merged since, at `d9fa251`, 5 Dec 2026 |

### In 30 seconds

- A project names its work-item convention in the `[items]` settings, as `[review]` names its review procedures. That convention ships a `shape.toml` beside its `SKILL.md`: the types, each type's sections and fields, and the links each type allows. With no convention named, TJ uses its own minimal shape.
- Four TJ tools, `create_item`, `view_item`, `update_item` and `link_items`, and the matching `tj item` commands, take typed sections, never a formatted body. TJ checks them against the shape and the tracker, then renders them natively.
- A create request stores what TJ sent, so a lost reply is found again even after the shape changes. Every tracker link is a later step that a retry finishes.
- dev-standards' `dev:work-items` keeps the judgement: which type to choose, parent or related, title style. Its `shape.toml` is the only home of the types and sections.

---

## 1. The boundary

| Inside | Outside | Talks to |
| --- | --- | --- |
| The shape format, TJ's minimal shape, and loading the selected one | What dev's or a company's shape says, which its publisher owns | The selected plugin's pinned tree ([2.1](#21-choosing-and-reading-the-shape)) |
| Checking a request against the shape and tracker, rendering it, and the stored request, in the Rust core | Creating types, labels, tags or fields in a tracker | GitHub REST and GraphQL through your `gh` |
| The four tools, served by `tj mcp`, and `tj item create`, `view`, `update`, `link` | Workflow states, removing links, boards, Projects fields ([requirements §4](requirements.md#4-non-goals)) | Azure Boards REST 7.1, Services and Server |
| `tj review`'s filed findings | The convention's prose, and [#255](https://github.com/tjentic/tjentic/issues/255)'s audit of its rules | |

---

## 2. The plan

### 2.1 Choosing and reading the shape

The `[items]` table names a convention skill, as `[review]` names task skills. The tracker entries `.tjentic/tracker.toml` holds today live in it, under `[items.trackers.<name>]`, once the [Rust-only switch](../rust-only/design.md#3-decisions) (R10) puts every setting on the configuration convention:

```toml
[items]
convention = "dev:work-items"

[items.trackers.issues]
provider = "github"
repository = "tjentic/tjentic"
create = "allow"
update = "allow"             # see 2.5
```

- **The switch makes `[items]` a table.** The convention allows only tables at the top level, so the switch moves today's `items = "required"`, the rule that a pull request links an issue, into a key of its own and changes `require-item.yml` to match. This design adds keys to the table the switch makes and follows the names it chooses; it never adds a second `items`.
- **Two scopes may set it:** the project file, `.tjentic/config.toml`, and the clone file, `.git/tjentic/config.toml`, which the clone's worktrees share and Git never commits. The clone wins key by key, as the convention says. A repository that can't commit TJ's files, such as an employer's, puts its tracker there, as an uncommitted `tracker.toml` does today.
- **TJ reads the project file at the default branch:** the remote's as last fetched, or with no remote the local one (`init.defaultBranch`, else `main` or `master`). `tj review` reads it at the pull request's base, as [review-gate D17](../review-gate/design.md#3-decisions) does today. No branch can choose its own shape, point a tracker elsewhere or grant itself `update` ([D12](#3-decisions-for-tommy)). The clone file is read where it is, since no branch carries it.
- **A missing `convention` means TJ's minimal shape**, as [the vision](../../VISION.md#3-principles) says for any procedure TJ applies. Adding the key later changes no repository that doesn't want it.
- **The shape file sits beside the named skill's `SKILL.md`.** TJ finds the skill `<plugin>:<skill>` in the plugin's pinned revision, the one a session loads and `tj review` reads ([plugins at their pins](../rust-only/design.md#24-plugins-at-their-pins)), as the clients find skills, and reads `shape.toml` in its folder. A skill the plugin lacks, a skill with no `shape.toml`, or a shape TJ can't read refuses every call that has to check or render, naming the setting, the file and the fault: a silent fallback would file items in the wrong shape. Retries of a stored request never load the shape ([2.6](#26-the-stored-request)).
- **TJ's minimal shape** is built in and read by the same parser: `Bug`, `Feature` and `Task`, each with one required `description` section and any links, and `[filing]` putting both parts in `description`. On Azure, Bug resolves to the Bug category, else the requirement category; Feature to the Feature category, else the Epic category. So in a Basic process Bug is an Issue and Feature an Epic, and every minimal type works on every process.

### 2.2 The shape format

TOML with `format = 1`. TJ refuses a format it doesn't know, naming the TJ version that reads it. Part of dev's shape:

```toml
format = 1

[filing]                     # how TJ files its own items, such as review findings
type = "task"
what = "what"                # takes TJ's description and its search marker
done = "done-when"           # takes the close condition; may be the same section as `what`

[types.feature]
name = "Feature"
sections = ["problem", "requirement", "acceptance"]
optional = ["what-happened"]
parents = ["epic"]           # absent: no parent allowed
related = "any"              # the default; or a list of types
blocked-by = "any"           # the default
github.type = "Feature"      # the default is `name`
azure-devops.category = "Microsoft.FeatureCategory"

[types.story]
name = "Story"
sections = ["requirement", "acceptance"]
parents = ["feature"]
azure-devops.category = "Microsoft.RequirementCategory"   # User Story, PBI, Requirement or Issue

[types.bug]
name = "Bug"
sections = ["what-happened", "expected", "steps", "evidence"]
parents = ["feature", "epic"]
azure-devops.category = ["Microsoft.BugCategory", "Microsoft.RequirementCategory"]  # the first the process has
azure-devops.field = "Microsoft.VSTS.TCM.ReproSteps"     # where sections without a field go

[sections.acceptance]
heading = "Acceptance criteria"
about = "Each check a person can observe once it's done"
form = "checklist"           # text (default), checklist or steps
azure-devops.field = "Microsoft.VSTS.Common.AcceptanceCriteria"

[fields.severity]            # a short value
types = ["bug"]              # optional unless `required = true`
azure-devops.field = "Microsoft.VSTS.Common.Severity"
github.field = "Severity"
values = ["1 - Critical", "2 - High", "3 - Medium", "4 - Low"]
```

- A type's `sections` are required, `optional` may be given, and any other section is refused. A `[fields]` entry applies to the `types` it names, and is required only with `required = true`.
- **A field with no home on a tracker** is written as a `Name: value` line at the top of the main text and read back from there ([gap 3](#4-gaps)). It has no home where the shape gives no table for that tracker, where the GitHub owner hasn't enabled issue fields, or where the Azure type lacks the named field. So no shape is unusable on a tracker that lacks its fields.
- Tracker tables hold the only tracker-specific facts, and only TJ reads them. An Azure type resolves by `category`, through the project's work item type categories, or by an explicit `azure-devops.type` for a custom one. A list of categories takes the first the process has. That works in Agile, Scrum, CMMI, Basic and inherited processes without listing names.
- The parser refuses: a `[filing]` type that requires anything beyond `what` and `done`; a link list naming an unknown type. A field declared both by the shape and in the repository's tracker entry takes the repository's declaration, with a warning naming both, so a publisher's new field never stops a repository.
- A tracker entry keeps its destination `fields`, which gain an optional `types` list. Its work item type goes, because the type comes from the request, and TJ refuses an entry that still has it, naming the replacement, as the configuration convention retires keys. No tjentic repository sets one, checked 5 Dec 2026. A destination becomes `{project}` alone.

### 2.3 Checks

Before recording a request or sending anything, TJ refuses, naming every fault at once:

| Fault | Checked against |
| --- | --- |
| No type, or one the shape doesn't declare | The shape |
| A required section or field missing or blank; an undeclared one; a value outside `values`; a section holding a level 1 or 2 heading, which would break reading it back | The shape |
| The type doesn't resolve, or two shape types resolve to one tracker type | GitHub: the repository's `issueTypes`, readable with `gh`'s default scopes for organisation and personal repositories (checked 4 Dec 2026). Azure: `_apis/wit/workitemtypecategories` and `workitemtypes`. |
| You can't set a type or labels: GitHub drops them silently below write access | GitHub: `repository.viewerPermission` |
| A label or Azure tag the tracker doesn't have | GitHub: `repos/…/labels`. Azure: `_apis/wit/tags`. TJ never creates one. |
| An Azure field the type marks `alwaysRequired` that the request leaves empty | Azure's `workitemtypes/{type}/fields` |
| A link whose target doesn't exist; whose type the shape doesn't allow; a second parent | The target's type, read from the tracker and mapped back through the shape. A target with no type, or one the shape doesn't declare, such as an item filed before this change, may be related or blocking, but not a parent: the refusal names its type and says to set it in the tracker ([D13](#3-decisions-for-tommy)). |

On Azure, TJ then sends the create patch with `validateOnly=true`, so Azure's own rules reject before anything is created.

### 2.4 Rendering

| Concept | GitHub Issues | Azure Boards |
| --- | --- | --- |
| Type | `type` in the create call | The `workitems/${type}` create path |
| Sections | Body: `## Heading` per section, in the shape's order | Each section with an `azure-devops.field` that the type has goes in that field. The rest go under `<h2>` headings in the type's main field, `System.Description` unless the type names one. |
| Checklist, steps | `- [ ]` items; a numbered list | `<ul>`; `<ol>` |
| Text | Markdown as written | Markdown converted to HTML by TJ, raw HTML escaped |
| Fields | `issue_field_values`, else a line in the body ([2.2](#22-the-shape-format)) | The field, in the same patch, else a line in the main field |
| Labels | `labels` in the create call | `System.Tags` |
| Parent | A later step: the sub-issue call, same owner only, as today | A later step: `System.LinkTypes.Hierarchy-Reverse`, as today |
| Related | TJ's own `## Related` section, always last in the body, one reference per line, so GitHub shows a cross-reference on each ([gap 1](#4-gaps)) | A later step: `System.LinkTypes.Related` |
| Blocked by | A later step: `dependencies/blocked_by` | A later step: `System.LinkTypes.Dependency-Reverse` |

After creating a GitHub issue, TJ reads it back. A type or label still missing despite the permission check is recorded and reported once, and the request completes: a retry would be dropped the same way.

### 2.5 The tools and commands

| Tool | Command | Does |
| --- | --- | --- |
| `create_item` | `tj item create` | `type`, `title`, `sections`, `fields`, `labels`, `parent`, `related`, `blocked_by`, `tracker`, `request_id`. Created once, as today. |
| `view_item` | `tj item view REF` | The item's type, title, state, sections, other text, fields, labels, parent, children, related and blocking items and URL, as JSON, the same for both trackers |
| `update_item` | `tj item update REF` | Replaces the title, named sections or fields, and adds or removes labels, checked as at creation. On GitHub, other text and the related list stay byte for byte. On Azure, unchanged sections keep the HTML Azure returned. A missing section is inserted at its place. |
| `link_items` | `tj item link REF --parent REF`, `--related REF` or `--blocked-by REF` | Adds one link between existing items, checked as at creation. A second parent is refused, naming the first. On GitHub, `--related` adds a line to the body's related list. |

- Each tool's input schema is fixed, so it never goes stale in a running session, and core §3.7's closed tool list holds. `sections` is an object of text or lists of text. TJ checks against the shape at each call, and a refusal lists every section, field and link the type takes, with each heading and `about`, so a first call made with only a type returns the whole shape of that type.
- `update_item` and `link_items` need `update = "allow"` in the item's tracker entry, read as [2.1](#21-choosing-and-reading-the-shape) says. An item outside every selected tracker is refused.
- `tj mcp` calls the same service as the CLI, in the same process. The CLI takes `--type`, `--section NAME=TEXT`, `--section-file NAME=PATH` (`-` for standard input), `--label`, `--related`, `--blocked-by` and the existing flags, or `--json PATH`. `--description` goes.
- Views, updates and links aren't recorded. A link the tracker already has counts as done. An update re-reads the item just before writing. Azure refuses a changed revision through a `test` on `/rev`; GitHub has no such check ([gap 5](#4-gaps)).
- **Reading back sections.** On GitHub, the body is split at every level 1 or 2 heading, using `pulldown-cmark`'s offsets so code fences don't split. A heading matching one of the type's is a section; `## Related` is the related list, each line's reference parsed; any other heading starts other text, kept in place with what follows it. On Azure the main field is split the same way at `<h1>` and `<h2>` with `scraper`, and returned as Markdown by `htmd`. Field lines at the top are read as fields.

### 2.6 The stored request

- A request stores its draft and its rendering: the resolved tracker type and the exact payload. The rendering is made afresh at each attempt that starts with nothing sent or after a refusal, checking the draft against the current shape again, since nothing exists yet; so a fixed setting reaches the tracker. It is stored with that attempt. Its identity still hashes the draft and destination.
- Sending, retrying and the lost-reply search use the stored rendering and load no shape. GitHub's search compares the stored body; Azure's queries the stored type and title. A shape change, or a shape this TJ can't read, between a lost reply and its retry can't hide the first item or stop its link steps. Restoring a request therefore skips the shape check. That departs from `rust:domain-design`'s rule that a restore runs the live checks, because the shape is an outside fact that can change and the rendering is what was sent.
- Each tracker link is a later step, stored with whether it's done. The request is `created` while any step is outstanding, and a retry runs only those, as the parent link works today. A step the tracker refuses with a client error other than 401, 403, rate limiting or a timeout, such as a sub-issue limit, is refused for good: the link's row keeps the reason, the output reports it once, and the request completes with the item in place.

### 2.7 `tj review` and the dev convention

- `tj review` files its findings as the shape's `[filing]` type, its lead and findings in `what` with its marker, its close condition in `done`.
- Its marker search no longer filters by type. On Azure, the query looks for the marker in `System.Description` and in the field `what` renders into, across every type. Findings filed before this change, or under an earlier `[filing]` type or field, are still found, as [review-gate D18](../review-gate/design.md#3-decisions) needs. GitHub's search was never typed.
- `dev:work-items` keeps only judgement, in generic words: which type to choose; that a bug relates to the feature or story it affects and takes a parent only when fixing it is part of delivering that feature; title style per type, with no type prefixes; labels for area, never type. Its `shape.toml` alone holds the types, sections, `about` text and allowed links. The convention's seven current rules came from TJ Agents unchecked: #255's audit covers them, and this change leaves them alone.

---

## 3. Decisions for Tommy

Each is undecided until Tommy accepts this page. Accepting it accepts each recommendation, except any he chooses otherwise.

| # | Question | Recommended | Gives up | Other options, and why not |
| --- | --- | --- | --- | --- |
| D1 | How a plugin declares the shape | A `shape.toml` beside the convention's `SKILL.md` ([2.2](#22-the-shape-format)) | A second file per convention | Frontmatter in `SKILL.md`: clients parse it and may reject keys. Per-repository tracker entries: a company's shape would be copied into every repository. |
| D2 | With no `[items] convention` | TJ's minimal shape, as the vision says for every procedure TJ applies, and as its 5 Dec principle that TJ works in any repository asks. A repository using dev sets `convention = "dev:work-items"`, this one included. | Your words of 4 Dec, "dev:work-items is the default"; each dev repository adds one line | Those words: TJ would know a plugin's name, and the vision line would need a dated change. Or the one selected plugin that ships a shape: adding a company plugin beside dev would then break item tools until a line chose one. |
| D3 | TJ's minimal shape | Bug, Feature and Task, one `description` section each | Structure beyond one section where no convention is named | Today's untyped item: no one could tell items apart. |
| D4 | dev's types | Epic, Feature, Story, Task, Bug. You add Epic and Story to the tjentic organisation's issue types and to any personal account that uses dev's shape; TJ refuses them until then, naming that fix. | A one-time setup per GitHub owner | Only Bug, Feature and Task: nothing above or below a feature. |
| D5 | A bug's link to the feature or story it affects | Related. A parent only when fixing it is part of delivering that feature. | The bug doesn't show in the feature's child list | Always a parent: Azure's backlog treats a bug as a requirement, so a bug under a Story nests items of one level, which it warns about. |
| D6 | Tool names | `create_item`, `view_item`, `update_item`, `link_items` | Four tools listed instead of one | One `item` tool with an action field: one schema can't say which inputs each action takes. `get_item`: `gh` and `az` say view and show. |
| D7 | Azure text | HTML converted from Markdown with `pulldown-cmark` | Azure's own Markdown editing of the field | Azure's Markdown field format: one-way per field and not on Azure DevOps Server. |
| D8 | Unknown labels and tags | Refused | An agent can't introduce a new tag; a person adds it first | Accepted: Azure creates a tag on first use, so a typo becomes a new tag. |
| D9 | Changing existing items | `update = "allow"` per tracker, refused by default | One setting before agents can update or link | Allowed wherever creating is: agents could rewrite your hand-written items without your say. |
| D10 | Where and when it's built | The Rust core, after the [Rust-only switch](../rust-only/design.md) merges: `main` is frozen until then, that design takes no new features, and its `tj mcp` and store are what this builds on | Nothing ships before the switch | Building it in the Python now: the switch deletes the Python. Adding it as a Rust-only stage: that design leaves new features out. |
| D11 | Creating where you can't set a type: below write access on GitHub, such as `tj review` filing in another owner's repository | Refused, naming the access needed; `tj review` reports the finding as not filed, as it does other refusals | Items TJ files untyped today in such repositories | Creating it untyped with the type written in the text: an item no one can tell apart, which goal 1 rules out. |
| D12 | Where `[items]` is read | The project file at the default branch, as a gate is, plus the clone file | The convention reads only gates at the target branch and other settings from the working tree; this treats `[items]` as a gate, so a branch's own change to it takes effect only once merged | The working tree: an agent's branch could grant itself `update` or point a tracker elsewhere. |
| D13 | A link target with no type, or a type the shape doesn't declare | Allowed as related or blocking, refused as a parent, naming its type and the fix | Filing under an untyped item, as `--parent` allows today, until someone sets its type | Allowed as a parent: the shape's hierarchy couldn't hold. Refused for every link: no new item could relate to anything filed before this change. |

---

## 4. Gaps

What a tracker can't do natively, which TJ works within rather than imitating:

1. GitHub has no "related" link. TJ keeps related items in a `## Related` list at the end of the body, and GitHub shows a cross-reference on each.
2. GitHub silently drops a type or label the caller may not set. TJ checks the permission first and reads back afterwards, and refuses below write access ([D11](#3-decisions-for-tommy)).
3. GitHub has issue fields only where the owner enables them, and an Azure process may lack a field the shape names. TJ writes such a field as a `Name: value` line at the top of the text and reads it back from there.
4. GitHub has no API to link an existing pull request to an issue apart from closing keywords. Azure has one, an `ArtifactLink`, which this change doesn't use.
5. GitHub has no conditional write for issues, so an update can overwrite an edit made between TJ's read and its write.
6. Neither API enforces a type hierarchy: Azure's is backlog behaviour only. TJ enforces the shape's.
7. Azure's Basic process has no Bug or Feature type, and GitHub's default issue types are Task, Bug and Feature. A shape lists fallback categories, as TJ's minimal shape does; a shape type that still doesn't resolve is refused, naming the types the tracker has.

---

## 5. What could go wrong

| Risk | What's done |
| --- | --- |
| A pin moves the shape mid-session | Schemas are fixed; each call reads the current shape. A stored request keeps its rendering ([2.6](#26-the-stored-request)). |
| A pin moves to a shape this TJ can't read | New requests are refused, naming the file and the TJ version that reads it. Retries of stored requests carry on. |
| A company process lacks a field the shape names | The field becomes a line in the main text ([gap 3](#4-gaps)); a section falls back to a heading in the main field. |
| Step 2's schema change resets the store | While the schema is in development, an older `store.sqlite3` is reset, keeping a complete copy beside it ([the store](../rust-only/design.md#28-the-store)). Tracker references, worktree claims, pull-request waits, reports, undelivered messages and pending create requests stay only in that copy. The build's pull request says so, and Tommy installs it with no live session and no wait or create pending, or with another schema change. If Tommy has declared the item tables stable by then, a migration carries them forward instead. |
| The prose and `shape.toml` contradict | The prose holds no type, section or link rule ([2.7](#27-tj-review-and-the-dev-convention)). `documentation:review` of the dev-standards change checks that. |
| A hand-written item is updated | Only where `update = "allow"`. Text outside the named sections, and the related list, stay as they were. |
| A GitHub section contains `##` | Refused at the check ([2.3](#23-checks)), so reading back never splits it wrongly |
| Extra reads slow each create | About five reads and, on Azure, a validation call per create, fine at agents' rates. Nothing is cached, so a tracker change shows at once. |

---

## 6. Tests

| Case | Done when |
| --- | --- |
| No type; a missing, blank or undeclared section; a value outside `values`; a `##` inside a section: refused with every fault, and the fake tracker received nothing | 1 |
| GitHub: the create call carries `type` and `labels`, the body's headings follow the shape's order, a checklist renders as `- [ ]` | 2 |
| Azure in Agile, Scrum, CMMI and Basic projects: Story resolves through its category; the minimal Bug and Feature resolve in Basic through their fallbacks; Repro Steps and Acceptance Criteria go in their fields where the type has them and under a heading where it doesn't | 2 |
| A bug with severity on a GitHub repository without issue fields: created, with `Severity: 2 - High` at the top of the body, and viewed back as the field | 2, 5 |
| An unknown label or tag, a forbidden parent type, a second parent, an untyped parent, a missing target: refused before sending. An untyped item as a related target: accepted. | 3 |
| A bug related to a feature, and a feature blocked by another: Azure gets Related and Dependency relations; GitHub's body ends with the related list and the dependency call is made | 4 |
| View of a GitHub and of an Azure item returns the same JSON keys; a hand-written issue's unmatched headings come back as other text, in place | 5 |
| Update replaces a bug's last section and leaves its related list and a hand-written `## Notes` byte for byte; update and link are refused without `update = "allow"` on the default branch, even when a branch adds it; allowed when the clone file grants it | 6 |
| A repository naming a test plugin's convention gets the shape beside that skill; one naming none gets the minimal shape; one naming a missing skill, or a skill with no `shape.toml`, is refused; a branch's edited `[items]` table is ignored; a tracker set only in the clone file is used | 7 |
| The Claude and Codex tool listings carry identical item schemas | 8 |
| `tj review` files a finding as the `[filing]` type, in both the minimal and dev shapes, and the next review finds its marker on Azure and GitHub, including an item filed before this change under another type | 9 |
| A lost reply, the shape changed or made unreadable, then a retry: the search finds the first item by its stored rendering, its link steps finish, and no second is created | 10 |
| A refused create, its tracker setting fixed, then run again: the new payload is sent | 1, 10 |
| GitHub below write access: refused, naming the access; `tj review` reports the finding not filed | 1, 9 |
| A parent step fails, then a retry runs only that step; a sub-issue limit completes the request with the reason reported; a type dropped despite the check is reported once | 2, 10 |
| CRLF line endings in any section give the same request ID as LF | 10 |
| A tracker entry's work item type is refused, naming the replacement; an Azure DevOps Server destination renders the same as Services | 7, 2 |

Unit tests cover shape parsing, checks and rendering. Adapter tests replay recorded tracker replies, as today, and store tests run on SQLite. Before step 2, a spike against a scratch repository and Azure project confirms the following, which the docs leave unconfirmed:

- GitHub's response to an unknown type or label.
- Whether triage access can set labels.
- How GitHub lists the issue fields an owner has enabled.

---

## 7. Running it and delivery

| Step | Pull request | Acceptance | State |
| --- | --- | --- | --- |
| 1 | This design, accepted | Tommy's go | Proposed |
| — | The [Rust-only switch](../rust-only/design.md#6-delivery) merges into `main`, making `[items]` a table | Its own | Building |
| 2 | TJ: shapes, checks, rendering, the stored request, `create_item` and `tj item create` for both trackers, `tj review`'s filing and its untyped marker search, `docs/items/`, `docs/workflows/README.md` for review's new refusal, the vision's and architecture page's lists of settings, and the settings check's knowledge of `convention` and `update`. dev's shape is a test fixture. | Tests 1–4 and 7–10. An installed `tj` creates one item of each minimal type in a scratch repository. | Not started |
| 3 | dev-standards: `dev:work-items`'s judgement and `shape.toml`, merged once step 2 is released, so the prose never asks agents to format items by hand. Tommy adds the Epic and Story issue types, and this repository sets `[items] convention = "dev:work-items"`. | `documentation:review`; an installed `tj` creates one item of each dev type here. | Not started |
| 4 | TJ: `view_item`, `update_item`, `link_items`, their commands, and `docs/items/` | Tests 5 and 6 | Not started |

Back up TJ's database before installing step 2, as [contributing](../../AGENTS.md#verify-a-contribution) says. To roll a step back:

1. Close every TJ session.
2. Install the build before the step.
3. Move step 2's `store.sqlite3` aside and put back the copy its reset kept beside it. An older build refuses a newer store rather than resetting it.
4. `git revert` the step's merge.

---

## 8. Checklist answers

### Rust

| Item | Answer |
| --- | --- |
| Crates | One crate, as today |
| Modules | `domain::item::shape` owns the shape and the check of a draft against it. `project::shape` reads `[items]` from the default branch and the clone file, finds the named skill in the pinned revision and reads its shape file, with its wire types. The adapters `github::issues` and `azure` own rendering and reading back. |
| Visibility | Shape types are `pub(crate)`; wire types are private to their modules |
| Wiring | The `item` command's module, from the Rust-only design's command module, and `tj mcp` each read the project, the shape and the clock, build the adapter, and pass them to the one service |
| Names | `Shape`, `ItemType`, `TypeKey`, `SectionKey`, `SectionText` (text or a list), `Sections`, `Label`, `Link`, `LinkKind` (parent, related, blocked-by), `Rendering` (an adapter's opaque payload), `ItemView` |
| Values | `TypeKey` and `SectionKey`: lowercase words with hyphens; `Sections`: no blank value and no level 1 or 2 heading; `Label`: non-blank. Each has a fallible constructor and its own error. |
| Entities | `Request` keeps its `TypedUuid`; it gains its `Rendering` and its link steps |
| Aggregates | `Request` is the root, owning its links' done flags; `complete` checks every step is done |
| State | `Progress` keeps its four states. `Created` now means any link step is outstanding, not only the parent. |
| Behaviour | `Shape::check(&Draft)` returns the checked draft or every fault; `Tracker::render` turns a checked draft into a `Rendering` |
| Events | None: nothing reacts to an item's creation besides the request itself |
| Ports | `Tracker` gains `resolve` (types, labels, fields, permission), `render`, `view`, `update` and `link`; `create` takes a `Rendering`. Two real adapters; no port exists for tests. |
| Wire and row types | Each adapter's request and response structs, and Diesel rows; no domain type derives serde except `Rendering`'s stored JSON |
| Storage | Diesel, in the Rust-only `store.sqlite3`. Its baseline is rewritten while the schema is in development: `item_requests` gains `item_type`, `sections`, `labels` and `rendering`, loses `description`, and gains an `item_request_links` table. The service's operation owns each transaction, as today: recording a request with its links, recording an attempt's rendering, and marking a step done. Failures map as the store's do today: a missing row is not found, a unique-key clash on the request ID is a conflict that returns the existing request, and a busy or unreadable database is unavailable. A request is restored from its row and its link rows without the shape check ([2.6](#26-the-stored-request)). |
| Error enums | `shape::LoadError` (missing skill, missing file, unreadable, unknown format, invalid, with every fault); `shape::CheckError` (every fault); `CheckError` gains `Shape`, `Resolve`, `Permission`, `UnknownLabel`. `LinkError` covers every link kind. `ViewError`: not found, refused, unavailable. `UpdateError`: those and `Conflict`, when Azure's `/rev` test fails. |
| Panics | None new. Rendering after a passed check can't fail. |
| Crates compared | Checked on crates.io and each repository, 5 Dec 2026. Markdown to HTML: `pulldown-cmark` 0.13.6 (released 30 Oct 2026, last commit 30 Nov, 2,267 dependents), over `comrak` 1.3.0 (3 Dec, 5 Dec, 351), whose GitHub-flavoured extras TJ doesn't need, and `markdown` 1.0.0 (23 Apr 2025, no commit since, 245). HTML parsing: `scraper` 0.29.0 (21 Oct, 16 Nov, 1,468) over raw `html5ever` 0.40.1 (14 Sep, 14 Nov), which `scraper` wraps. HTML to Markdown: `htmd` 0.7.0 (29 Nov, 4 Dec, 148) over `html2md` 0.2.17 (20 Aug, 21 Aug, 86). |
| Tests | [Section 6](#6-tests); unit tests beside the code, adapters and store in `tests/it` |
| Toolchain | Unchanged; no `unsafe` |

### Python

Not applicable: the Rust-only switch deletes TJ's Python before this is built, and `tj mcp` lists the tools from Rust.

---

## 9. Open questions

- [ ] D1 to D13. Owner: Tommy.
- [ ] Whether a view or update accepts an item whose tracker type the shape doesn't declare. The recommendation is view yes, update no. Owner: step 4's build.

<details>
<summary>Change log</summary>

| Date | Change |
| --- | --- |
| 5 Dec 2026 | After `tj review` of 2927568: `[items]` comes from the table the switch makes, and the clone file may set it; the shape sits beside the named skill; retries never load the shape; fields are optional unless required, and a field with no home becomes a line; GitHub read-back splits at every heading and keeps the related list; the review's marker search is untyped; categories take fallbacks, so the minimal shape works in Basic; D13 for untyped link targets; the rollback restores the store's copy. |
| 5 Dec 2026 | Built on the designs merged since: after the Rust-only switch, `tj mcp` serves the tools and the store is `store.sqlite3`; the settings move to `[items]` and its tracker entries, per the configuration convention; the shape is read from the pinned revision, not an install; D10 rewritten and D12 added. |
| 4 Dec 2026 | After the third pass: update and link read the whole tracker entry at the default branch; the no-remote fallback is the local default branch; 401 and 403 stay retryable; step 2 updates the review docs. |
| 4 Dec 2026 | After the second pass: the payload is rendered at each fresh attempt; `update` is read at the default branch; D11 added; the shape's sources, permanent link refusals and field precedence are defined; the hierarchy leaves the prose. |
| 4 Dec 2026 | After the independent review: <br>• The stored request keeps its rendering, and every link is a later step. <br>• Tool schemas are fixed. <br>• The shape is read at the default branch. <br>• The prose holds judgement only. <br>• Added: dependency links, Azure categories, GitHub issue fields, the update policy, the `[filing]` checks, the table losses and the full checklists. <br>• Delivery puts TJ before the prose. |
| 4 Dec 2026 | Proposed. |

The API facts come from GitHub's and Microsoft's REST docs, read 4 Dec 2026. GitHub's `issueTypes` was checked live. Section 6's spike covers what isn't verified.

</details>
