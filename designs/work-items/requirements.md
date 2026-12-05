# Typed, structured and linked work items: requirements

| Fact | Value |
| --- | --- |
| Status | Proposed, 4 Dec 2026. Written with its design at the handoff's request; Tommy accepts this page first. |
| Item | [#317](https://github.com/tjentic/tjentic/issues/317) |
| Example | [#316](https://github.com/tjentic/tjentic/issues/316), a Feature written by hand in the shape this asks for |
| Decided | Tommy, 4 Dec 2026: items must be told apart at a glance; the rules hold for any tracker, Azure Boards included; tracker-specific parts belong in TJ, not prose; a bug linked to the feature or story it affects is normal. Later that day: "the shape comes from the project's selection: dev:work-items is the default, a company plugin's convention such as company:work-items replaces it, and a repository that selects no standards gets TJ's own minimal default", chosen the way `.tjentic/config.toml` chooses the review procedure; and one set of TJ tools for both clients and every tracker: create, update, view and link. |
| Design | [design.md](design.md) |

### In 30 seconds

- Every item TJ creates has a type, the sections its type needs and its links, rendered natively in GitHub Issues and Azure Boards.
- The project's selected convention declares that shape. A company's convention can replace the dev one; a repository with no standards gets TJ's minimal shape.
- Agents get one set of TJ tools, for creating, viewing, updating and linking items, the same in Claude and Codex and for every tracker.
- Proposed level: full, because the Rust core's structure and TJ's store schema change, and plugin publishers will write the shape's format.

---

## 1. The problem

TJ creates an item from a title and one free-text description. On 4 Dec 2026 the coordinating tab filed #289, #291, #292, #308, #309, #310, #311, #312 and #316 that way: one paragraph each, no type, no acceptance criteria, no links. Tommy couldn't triage them: "you need to add tags and stuff like that, actually make it proper like Azure DevOps".

Nothing else holds the shape either. The `dev:work-items` convention says when to create and resolve an item but never what an item contains, and its seven rules all came from TJ Agents unchecked ([#255](https://github.com/tjentic/tjentic/issues/255)). To view, update or link an item, agents call `gh` or the Azure CLI themselves, each formatting it differently. An employer may require a quite different shape in its Azure DevOps process, which no fixed shape in TJ could meet.

---

## 2. Who it's for

- Anyone going through a project's items, in GitHub or Azure Boards, starting with Tommy.
- Agents in `tj claude` and `tj codex` sessions, which create and change items through TJ.
- Publishers of a standards plugin, such as dev-standards or a company's own, who declare a shape.
- `tj review`, which files the findings outside a pull request's change as items.

---

## 3. Goals

1. **Told apart at a glance.** Each item shows its type in the tracker's own type field, and its sections in the same order under the same headings as every item of that type.
2. **The shape is per project.** The convention the project selects declares the types, each type's required sections and fields, and the links each type may have. Another plugin's convention can replace the dev one. A repository that selects none gets TJ's minimal shape.
3. **Same for every tracker.** The same request makes an equivalent item in GitHub Issues and Azure Boards. TJ renders it with each tracker's native types, fields and links; agents never format an item.
4. **TJ refuses what breaks the shape** before it sends anything: no type, a missing required section or field, a label the tracker doesn't have, or a link the shape doesn't allow.
5. **Links are first-class.** An item can have a parent, related items and items it depends on. A bug can link to the feature or story it affects.
6. **One set of tools.** Creating, viewing, updating and linking an item are TJ tools with the same names and inputs in Claude and Codex, and `tj item` commands with the same rules.

---

## 4. Non-goals

- Creating types, labels, tags or fields in a tracker. Those are the tracker administrator's settings.
- Judging what an item says, beyond its required parts being present. Title style and content quality belong to the convention and review.
- Reshaping the items filed before this change.
- Boards, sprints, iterations, assignees, priority and GitHub Projects fields.
- Moving an item through workflow states. Closing on merge stays with TJ's existing closeout.
- Removing a link.
- Trackers other than GitHub Issues and Azure Boards.

---

## 5. Constraints

- Standards are optional. Every tool works in a repository that selects no plugin.
- The shape comes from the project's committed selection and the plugin's published content, never from text an agent supplies or a branch it edits.
- No client hooks: the tools come from TJ's own tool server.
- Azure DevOps Services and Azure DevOps Server, on Linux, macOS and Windows.
- A create still happens once: a lost reply never makes a second item, even if the shape changes before the retry.
- What a tracker can't represent natively is recorded as a gap. Where TJ stands in with text, the gap says so.
- Changing an existing item is a permission of its own, granted per tracker as creation is.

---

## 6. Done when

1. Creating an item with no type, or without a section or field its type requires, is refused with the names of what's missing, and nothing reaches the tracker.
2. On GitHub the item has its issue type set and its sections as headings in the shape's order; on Azure Boards it has its work item type and each section in the field the shape names.
3. A label the tracker doesn't have, or a link the shape doesn't allow for the type, is refused before sending.
4. A bug created with a related link to a feature, and a feature that depends on another, show those links in the tracker natively where it has them.
5. Viewing an item returns its type, title, sections, labels, links, state and URL in one form for both trackers.
6. Updating an item's sections or labels, and linking two existing items, follow the same rules as creating one, and are refused where the project hasn't allowed changes.
7. A repository whose config names a different convention gets that convention's shape. One that names none gets TJ's minimal shape.
8. Claude and Codex sessions list the same item tools with the same input schemas.
9. `tj review` still files its findings, now as a typed item, and still finds them again.
10. A create whose reply was lost, retried after the shape changed, finds the first item instead of making a second.

---

## 7. Blast radius and proposed level

Full. The Rust core's item types and TJ's store schema change, which this repository's floors put at full. The tool schemas and `tj item` commands change for every agent (B2). The shape's declaration is a format other publishers write and TJ reads across releases (B2). The `dev:work-items` convention reaches every session through its pin (B4). Updating and linking let agents change items they didn't create (B5). The store's change rebuilds TJ's database, as its schema policy says (B1 no).

---

## 8. Links

- [Vision](../../VISION.md): standards hold conventions and tasks, and TJ holds the harness; standards are optional; a repository names the procedure TJ applies; TJ works in any repository that uses it (5 Dec 2026).
- [The Rust-only design](../rust-only/design.md), on whose `tj` this is built, and the [configuration convention](https://github.com/tjentic/dev-standards/blob/main/plugins/dev/skills/conventions/configuration/SKILL.md) its settings follow.
- [The review gate](../review-gate/design.md), whose filing of findings is a consumer.
- [Creating items today](../../docs/items/README.md).

---

## 9. Open questions

- [ ] Which types and sections dev's shape declares; the design proposes Epic, Feature, Story, Task and Bug. Owner: Tommy, with the design.
- [ ] Whether updating an item should later move it through workflow states. Owner: Tommy.
