# Typed, structured and linked work items: design

| Fact | Value |
| --- | --- |
| Status | Proposed |
| Level | Full: it reshapes the Rust core's item types and TJ's store schema, and plugin publishers write the shape format it reads (B2) |
| Requirements | [requirements.md](requirements.md), Proposed. Tommy accepts them before this page; this page doesn't repeat them. |
| Item | [#317](https://github.com/tjentic/tjentic/issues/317) |
| Follows | [Core design §3.7](../core.md#37-tjs-tools-and-errors), whose one `create_item` row becomes the four item tools below; [the review gate](../review-gate/design.md), whose filing of findings becomes a typed item |
| Code read | `main` at `f2ac792`, 4 Dec 2026 |

### In 30 seconds

- A project names its work-item convention in `.tjentic/config.toml`, as it names its review procedure. That convention ships a `shape.toml` beside its `SKILL.md`, declaring the types, each type's sections and fields, and the links each type allows. With no convention named, TJ uses its own minimal shape.
- Four TJ tools, `create_item`, `view_item`, `update_item` and `link_items`, and the matching `tj item` commands, take typed sections, never a formatted body. TJ checks them against the shape and the tracker, then renders them natively: GitHub issue types, headings, sub-issues; Azure work item types, fields and links.
- dev-standards' `dev:work-items` gets the generic convention and dev's shape: Epic, Feature, Story, Task and Bug.

---

## 1. The boundary

| Inside | Outside | Talks to |
| --- | --- | --- |
| The shape format, TJ's minimal shape, loading the selected one | What dev's or a company's shape says, which its publisher owns | The selected plugin's installed copy, checked against its marketplace pin, as `tj review` reads conventions |
| Checking a request against the shape and the tracker, and rendering it, in the Rust core's item adapters | Creating types, labels, tags or fields in a tracker | GitHub REST and GraphQL through your `gh` |
| The four tools, served today by the Python tool server, and `tj item create`, `view`, `update`, `link` | Workflow states, boards and Projects fields ([requirements §4](requirements.md#4-non-goals)) | Azure Boards REST 7.1, Services and Server |
| `tj review`'s filed findings, and the stored create request | The convention's prose and the [#255](https://github.com/tjentic/tjentic/issues/255) audit of its rules | |

---

## 2. The plan

### 2.1 Choosing the shape

`.tjentic/config.toml` names a convention skill, as `review` names a task skill:

```toml
work-items = "dev:work-items"
```

TJ reads `skills/conventions/work-items/shape.toml` from that plugin's installed copy, refusing an install that is missing or behind its pin, as `tj review` does. With no `work-items` line, TJ uses its minimal shape. A line naming a skill with no `shape.toml`, or a shape TJ can't read, refuses every item tool with the file and the fault: a silent fallback would file items in the wrong shape.

TJ's minimal shape, built in and read by the same parser, has `Bug`, `Feature` and `Task`, each with one required `description` section and any links. Those three are GitHub's default issue types and exist in every Azure process but Basic.

### 2.2 The shape format

TOML, `format = 1`. TJ refuses a format it doesn't know, naming the TJ version that reads it.

```toml
format = 1

[filing]                       # how TJ files its own items, such as review findings
type = "task"
what = "what"                  # the section that takes TJ's description
done = "done-when"             # the section that takes its close condition

[types.feature]
name = "Feature"               # the tracker type, unless a tracker table says otherwise
sections = ["problem", "requirement", "acceptance"]
optional = ["evidence"]
parents = ["epic"]             # absent: no parent allowed
related = "any"                # the default

[types.story]
name = "Story"
sections = ["requirement", "acceptance"]
parents = ["feature"]
azure-devops.type = ["User Story", "Product Backlog Item", "Requirement", "Issue"]

[types.bug]
name = "Bug"
sections = ["what-happened", "expected", "steps", "evidence"]
parents = ["feature", "epic"]
azure-devops.field = "Microsoft.VSTS.TCM.ReproSteps"   # where sections without a field go

[sections.acceptance]
heading = "Acceptance criteria"
about = "Each check a person can observe once it's done"
form = "checklist"             # text (default), checklist or steps
azure-devops.field = "Microsoft.VSTS.Common.AcceptanceCriteria"

[fields.severity]              # a short value, such as an Azure field
azure-devops.field = "Microsoft.VSTS.Common.Severity"
values = ["1 - Critical", "2 - High", "3 - Medium", "4 - Low"]
```

- A type's `sections` are required and `optional` may be given; any other section is refused. A type lists the `fields` it requires the same way.
- `github.type` and `azure-devops.type` list candidate tracker type names. TJ takes the first the tracker has enabled, so one shape fits Agile, Scrum, CMMI and Basic. With no list, the candidate is `name`.
- Tracker tables hold the only tracker-specific facts, and only TJ reads them. The convention's prose stays generic.
- `.tjentic/tracker.toml` keeps its per-destination `fields`. Its `work_item_type` goes: the type comes from the request. TJ refuses a tracker file that still has it, naming the replacement.

### 2.3 Checks

Before recording a request or sending anything, TJ refuses, naming every fault at once:

| Fault | Checked against |
| --- | --- |
| No type, or one the shape doesn't declare | The shape |
| A required section or field missing or blank; an undeclared one; a value not in `values` | The shape |
| No candidate type enabled in the tracker | GitHub: the repository's `issueTypes`, which reads with `gh`'s default scopes for organisation and personal repositories alike (checked 4 Dec 2026). Azure: `_apis/wit/workitemtypes`. |
| A label the repository doesn't have, or an Azure tag the project doesn't have | GitHub: `repos/…/labels`. Azure: `_apis/wit/tags`. TJ never creates one, though Azure would. |
| A parent or related item whose type the shape doesn't allow, or that doesn't exist | The other item's type, read from the tracker and mapped back through the shape |
| A shape field, or a field the Azure type marks `alwaysRequired`, that nothing supplies or that the type lacks | Azure: `workitemtypes/{type}/fields`. TJ's message is clearer than Azure's rejection. |

### 2.4 Rendering

| Concept | GitHub Issues | Azure Boards |
| --- | --- | --- |
| Type | `type` in the create call | The `workitems/${type}` create path |
| Sections | Body: `## Heading` per section, in the shape's order | Each section with an `azure-devops.field` in that field; the rest under `<h2>` headings in the type's main field, `System.Description` unless the type names one |
| Checklist, steps | `- [ ]` items; a numbered list | `<ul>`; `<ol>` |
| Text | Markdown as written | Markdown converted to HTML by TJ, raw HTML escaped |
| Fields | A bold `Name: value` line at the top of the body (gap 3) | The field, in the same patch |
| Labels | `labels` in the create call | `System.Tags` |
| Parent | `parent_issue_id` in the create call, same owner only, as today | `System.LinkTypes.Hierarchy-Reverse` in the same patch |
| Related | A `## Related` section listing the items; GitHub shows a cross-reference on each (gap 1) | `System.LinkTypes.Related` in the same patch, shown on both items |

GitHub drops a type, label or parent the caller can't set without an error. TJ reads the issue back after creating it and reports each dropped part as a failed later step, as a failed parent link is today: the item exists, and the message says it needs push or triage access.

### 2.5 The tools and commands

| Tool | Command | Does |
| --- | --- | --- |
| `create_item` | `tj item create` | `type`, `title`, `sections`, `fields`, `labels`, `parent`, `related`, `tracker`, `request_id`. Created once, as today. |
| `view_item` | `tj item view REF` | The item's type, title, state, sections, other text, fields, labels, parent, children, related items and URL, as JSON, the same for both trackers |
| `update_item` | `tj item update REF` | Replaces the title, named sections or fields, adds or removes labels. Other text stays byte for byte, and a missing section is inserted at its place. |
| `link_items` | `tj item link REF --parent REF` or `--related REF` | Adds one link between existing items, checked as at creation |

- The listener builds each tool's input schema from the shape: `type` is an enum of its types, and `sections` has one property per section, described by its heading, `about` and the types that require it, an array for a checklist or steps. Claude and Codex list the same schemas from the same call. An agent reads what each section means when it calls the tool.
- The CLI takes `--type`, `--section NAME=TEXT`, `--section-file NAME=PATH` (`-` for standard input), `--label`, `--related` and the existing flags. `--description` goes.
- Views, updates and links aren't recorded: repeating one does nothing more. A link the tracker already has counts as done. An update re-reads the item just before writing. Azure refuses a changed revision through a `test` on `/rev`; GitHub has no such check (gap 5).

### 2.6 Storage and `tj review`

- A create request stores its type, sections, labels and related items, and its identity hashes them all with the rest. `description` goes. That rewrites the schema's baseline, and TJ replaces the database on first run, keeping the old one beside it, as its schema policy says.
- A lost reply is looked up as today, with Azure's query on the resolved type.
- `tj review` files its findings as the shape's `[filing]` type: its lead and findings in `what`, its close condition in `done`. Its marker search reads the field `what` renders into. Every shape must have `[filing]`, so TJ never guesses a type for its own items.

### 2.7 The dev convention

`dev:work-items` gains, in generic words: each type's meaning; the hierarchy Epic > Feature > Story > Task, with Bug beside Story; what each section must say; when an item gets a parent, and that a bug links to the feature or story it affects as related; title style per type, and no type prefixes in titles; and labels for area, never for type. Its `shape.toml` declares the same. All seven of its current rules came from TJ Agents unchecked: [#255](https://github.com/tjentic/tjentic/issues/255)'s dev audit covers them, and this change keeps them as they are.

---

## 3. Decisions for Tommy

| # | Question | Recommended | Other options, and why not |
| --- | --- | --- | --- |
| D1 | How a plugin declares the shape | A `shape.toml` beside the convention's `SKILL.md` (2.2) | Frontmatter in `SKILL.md`: clients parse it and may reject keys. Per-repository `tracker.toml`: a company's shape would be copied into every repository. |
| D2 | When `config.toml` names no convention | TJ's minimal shape, as `review` falls back to TJ's own instructions. This repository adds `work-items = "dev:work-items"`. | `dev:work-items` whenever dev is selected: TJ would know a plugin's name, and a company repository selecting dev would get dev's shape by accident. |
| D3 | TJ's minimal shape | Bug, Feature and Task, one `description` section each, any links | Today's untyped item: no one could tell items apart. |
| D4 | dev's types | Epic, Feature, Story, Task, Bug. An owner adds Epic and Story to the tjentic organisation's issue types, which TJ won't do. | Only #317's Bug, Feature and Task: no layer above a feature or below it. |
| D5 | How a bug links to the feature or story it affects | Related, on both trackers. A parent only when fixing it is part of delivering that feature. | Always a parent: Azure treats a bug as a requirement under a Feature, so a bug under a Story nests items of the same level, which Azure's backlog warns about. |
| D6 | Tool names | `create_item`, `view_item`, `update_item`, `link_items` | One `item` tool with an action field: its schema can't say which inputs each action takes. `get_item`: `gh` and `az` say view and show. |
| D7 | Azure text | HTML converted from Markdown by TJ with `pulldown-cmark` | Azure's Markdown field format: one-way per field, and not on Azure DevOps Server. |
| D8 | Unknown labels and tags | Refused | Azure creates a tag on first use, so a typo becomes a new tag. |
| D9 | Where the code lives | The Rust core, behind the existing `items` command. The Python tool server forwards the four tools until core step 3's `tool::Tool` list serves them. | The Python launcher: new code goes in the Rust core (Tommy, 2 Dec 2026). |
| D10 | Delivery order | Create first, then view, update and link (section 7) | All four at once: one large pull request to review. |

---

## 4. Gaps

What a tracker can't do natively, which TJ works within rather than imitating:

1. GitHub has no "related" link. TJ lists related items in the body, and GitHub shows a cross-reference on each.
2. GitHub silently drops a type, label or parent the caller may not set. TJ reads back and reports (2.4).
3. GitHub has no general per-issue field. Its issue fields are dropped unless the owner enables them, so a shape's fields render as body lines.
4. Neither tracker's API links an existing pull request to an item apart from text: closing keywords on GitHub, `AB#` on Azure. Out of this change.
5. GitHub has no conditional write for issues, so an update can overwrite an edit made between TJ's read and its write.
6. Neither API enforces a type hierarchy: Azure's is backlog behaviour only. TJ enforces the shape's.
7. Azure's Basic process has no Bug or Feature. A shape type with no candidate there is refused, naming the types the project has.
8. Removing a link is not a tool yet.

---

## 5. What could go wrong

| Risk | What's done |
| --- | --- |
| The convention's prose and its `shape.toml` drift | Both live in one skill folder and change in one pull request. TJ's tool schema carries each section's `about`, so the agent sees the enforced shape when it calls. |
| A plugin update changes the shape mid-session | The tool server reads the shape at each tool listing and call, as pins move. A stored request keeps the draft it was made with. |
| A company process lacks a field the shape names | Refused before sending, naming the shape, the type and the field (2.3) |
| The database rebuild drops pending create requests | The schema policy keeps the old database beside the new one. The build's PR says so. |
| An agent puts a type in a label or title | The convention says not to, and the type field makes it pointless. |
| Re-reading types, labels and fields slows each create | Up to four extra reads per create, which is acceptable at agents' rates. TJ caches nothing, so a tracker change shows at once. |

---

## 6. Tests

| Case | Done when |
| --- | --- |
| No type; a missing, blank or undeclared section; a field value outside `values`: refused with every fault, and the fake tracker received nothing | 1 |
| GitHub: the create call carries `type`, the body's headings follow the shape's order, and a checklist renders as `- [ ]` | 2 |
| Azure: the patch puts Repro Steps and Acceptance Criteria in their fields and the rest under headings in the main field, and resolves Story to `Product Backlog Item` in a Scrum project | 2 |
| An unknown label or tag, a parent type the shape forbids, a missing parent: refused before sending | 3 |
| A bug related to a feature: Azure gets a Related relation; GitHub's body lists the feature | 4 |
| View of a GitHub and of an Azure item returns the same JSON keys; a hand-written issue's unmatched text comes back as other text | 5 |
| Update replaces one section and leaves the rest of the body byte for byte; link refuses what create would | 6 |
| A repository naming a test plugin's convention gets its shape; one naming none gets the minimal shape; one naming a skill with no `shape.toml` is refused | 7 |
| The Claude and Codex tool listings carry identical item schemas | 8 |
| `tj review` files a finding as the `[filing]` type with its marker found again by the next review | 9 |
| A GitHub type dropped for lack of access is reported as a failed later step | 2 |
| A `tracker.toml` with `work_item_type` is refused, naming the replacement | 7 |

Unit tests cover shape parsing and checks; adapter tests use recorded tracker replies, as today; the store tests run on SQLite. Before the build, a spike against a scratch repository and Azure project confirms GitHub's behaviour for an unknown type and label, and Azure's for relations in the create patch, which the docs leave unconfirmed.

---

## 7. Running it and delivery

| Step | Pull request | Acceptance |
| --- | --- | --- |
| 1 | dev-standards: `dev:work-items`'s convention and `shape.toml`. TJ ignores the file until step 2. An owner adds the Epic and Story issue types to the tjentic organisation. | `documentation:review` passes; the shape parses with step 2's parser in its tests |
| 2 | TJ: shapes, checks, rendering, the store, `create_item` and `tj item create` for both trackers, `tj review`'s filing, `docs/items/`, and `work-items = "dev:work-items"` here | Tests 1–4, 7–9; an installed `tj` creates one item of each dev type in this repository |
| 3 | TJ: `view_item`, `update_item`, `link_items` and their commands, and `docs/items/` | Tests 5, 6 |

Rollback is `git revert` of a step and a database rebuild, which keeps the newer database beside it. Back up TJ's database before installing step 2, as [contributing](../../AGENTS.md#verify-a-contribution) says.

---

## 8. Checklist answers

**Rust.** One crate, as today. `domain::item::shape` owns the shape: `Shape`, `ItemType`, `Section`, `Form` and `LinkKind`, parsed from wire types in a new `project::shape` module, which also reads the config line; only the parsed types are public to the crate. `Draft` gains a type key, `Sections` (a map with no blank values), `Labels` and related references, built only through the shape's check, which returns a `ShapeError` with every fault. `CheckError` gains `Shape(ShapeError)`, `UnknownLabel` and `TypeUnavailable`. The `Tracker` port gains `types`, `labels`, `view`, `update` and `link`, implemented by both adapters; no port exists only for tests. Store: Diesel, the schema's baseline rewritten, `item_requests` gaining `item_type`, `sections` and `labels` columns and an `item_request_related` table. One new dependency, `pulldown-cmark` 0.13.6 (2,267 dependents, released 30 Oct 2026), chosen over `comrak` (351) and `markdown` (245, last release April 2025). No `unsafe`, toolchain unchanged.

**Python.** `tjentic.tracker` asks the listener for the schemas and forwards each call; it parses no shape. One module, no new dependency.

**Diesel.** The baseline is rewritten, not migrated, as the schema policy says; restore rebuilds a draft through the shape-free `Draft` constructor so a stored request outlives a shape change.

---

## 9. Open questions

| Question | Who answers |
| --- | --- |
| D1 to D10 | Tommy |
| Whether a view or update should accept an Azure item of a type the shape doesn't declare | Settled in step 3's build; the recommendation is view yes, update no |

---

## 10. Change log

| Date | Change |
| --- | --- |
| 4 Dec 2026 | Proposed. The API facts come from GitHub's and Microsoft's REST docs read that day; GitHub's `issueTypes` was checked live. GitHub's handling of an unknown type or label and Azure's relations in the create patch are not verified (section 6's spike). |
