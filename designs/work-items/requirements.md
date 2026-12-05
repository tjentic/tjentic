# Typed, structured and linked work items: requirements

| Fact | Value |
| --- | --- |
| Status | Proposed, 4 Dec 2026. Written with its design at the handoff's request; Tommy accepts this page first. |
| Item | [#317](https://github.com/tjentic/tjentic/issues/317). [#316](https://github.com/tjentic/tjentic/issues/316) is a Feature written by hand in the shape this asks for. |
| Decided | Tommy, 4 Dec 2026: items must be told apart at a glance; the rules hold for any tracker; tracker-specific parts belong in TJ, not prose; a bug linked to the feature or story it affects is normal. Later that day: the shape comes from the project's selection, chosen as `.tjentic/config.toml` chooses the review procedure, and a company plugin's convention can replace dev's; one set of TJ tools serves both clients and every tracker: create, update, view and link. He also said "dev:work-items is the default"; goal 2 departs from that, as the first [open question](#9-open-questions) asks him to confirm. |
| Design | [design.md](design.md) |

### In 30 seconds

- Every item TJ creates has a type, the sections its type needs and its links, rendered natively in GitHub Issues and Azure Boards.
- The project's selected convention declares that shape. A company's can replace dev's; a repository with none gets TJ's minimal shape.
- Agents get one set of TJ tools to create, view, update and link items, the same in Claude and Codex and for every tracker.
- Proposed level: full.

---

## 1. The problem

TJ creates an item from a title and one free-text description. On 4 Dec 2026 the coordinating tab filed #289, #291, #292, #308 to #312 and #316 that way: one paragraph each, no type, no acceptance criteria, no links. Tommy couldn't triage them: "you need to add tags and stuff like that, actually make it proper like Azure DevOps".

Nothing else holds the shape. `dev:work-items` says when to create and resolve an item, never what it contains, and its seven rules came from TJ Agents unchecked ([#255](https://github.com/tjentic/tjentic/issues/255)). To view, update or link an item, agents call `gh` or the Azure CLI themselves, each formatting it differently. An employer's Azure DevOps process may need a quite different shape.

## 2. Who it's for

- Anyone going through a project's items, in GitHub or Azure Boards, starting with Tommy.
- Agents in `tj claude` and `tj codex` sessions, which create and change items through TJ.
- Publishers of a standards plugin, such as dev-standards or a company's own, who declare a shape.
- `tj review`, which files the findings outside a pull request's change as items.

## 3. Goals

1. **Told apart at a glance.** Each item shows its type in the tracker's own type field, and its sections in the same order under the same headings as every item of that type.
2. **The shape is per project.** The selected convention declares the types, each type's required sections and fields, and the links each type may have. Another plugin's can replace dev's. A repository that selects none gets TJ's minimal shape.
3. **Same for every tracker.** The same request makes an equivalent item in GitHub Issues and Azure Boards, rendered with each tracker's native types, fields and links. Agents never format an item.
4. **TJ refuses what breaks the shape** before sending anything: no type, a missing required section or field, a label the tracker lacks, or a link the shape doesn't allow.
5. **Links are first-class.** An item can have a parent, related items and items it depends on.
6. **One set of tools.** Creating, viewing, updating and linking are TJ tools with the same names and inputs in Claude and Codex, and `tj item` commands with the same rules.

## 4. Non-goals

- Creating types, labels, tags or fields in a tracker: the administrator's settings.
- Judging what an item says beyond its required parts.
- Reshaping items filed before this change.
- Boards, sprints, iterations, assignees, priority and GitHub Projects fields.
- Workflow states; closing on merge stays with TJ's closeout. Removing a link.
- Trackers other than GitHub Issues and Azure Boards.

## 5. Constraints

- Standards are optional: every tool works, for every tracker process, in a repository that selects no plugin.
- The shape and the right to change items come from settings no branch an agent edits can change.
- No client hooks: the tools come from TJ's own tool server.
- Azure DevOps Services and Server, on Linux, macOS and Windows.
- A create happens once: a lost reply never makes a second item, even if the shape changes before the retry.
- What a tracker can't represent natively is recorded as a gap, saying where TJ stands in with text.
- Changing an existing item is a permission of its own, granted per tracker.

## 6. Done when

1. Creating an item with no type, or without a section or field its type requires, is refused with the names of what's missing, and nothing reaches the tracker.
2. On GitHub the item has its issue type and its sections as headings in the shape's order; on Azure Boards, its work item type and each section in the field the shape names.
3. A label the tracker lacks, or a link the shape doesn't allow, is refused before sending.
4. A bug related to a feature, and a feature that depends on another, show those links natively where the tracker has them.
5. Viewing an item returns its type, title, sections, labels, links, state and URL in one form for both trackers.
6. Updating sections or labels, and linking two items, follow the creation rules, and are refused where the project hasn't allowed changes.
7. A repository naming a convention gets its shape; one naming none gets TJ's minimal shape.
8. Claude and Codex sessions list the same item tools with the same input schemas.
9. `tj review` still files its findings, now typed, and still finds them again.
10. A create whose reply was lost, retried after the shape changed, finds the first item instead of making a second.

## 7. Blast radius and proposed level

Full, because:
- the Rust core's item types and TJ's store schema change, which this repository's floors put at full;
- the tools, the `tj item` commands and the shape format are read by every agent and by other publishers across releases (B2);
- `dev:work-items` reaches every session through its pin (B4);
- updating and linking let agents change items they didn't create (B5).

## 8. Links

- [Vision](../../VISION.md): standards optional; a repository names the procedure TJ applies; TJ works in any repository (5 Dec 2026).
- [The Rust-only design](../rust-only/design.md), on whose `tj` this is built, and the [configuration convention](https://github.com/tjentic/dev-standards/blob/main/plugins/dev/skills/conventions/configuration/SKILL.md) its settings follow.
- [The review gate](../review-gate/design.md), whose filing is a consumer; [creating items today](../../docs/items/README.md).

## 9. Open questions

- [ ] With no convention named, TJ's minimal shape (goal 2) rather than `dev:work-items`, as you said on 4 Dec. The design's D2 gives the reasons. Owner: Tommy.
- [ ] Which types and sections dev's shape declares; the design proposes Epic, Feature, Story, Task and Bug. Owner: Tommy.
- [ ] Whether updating an item should later move it through workflow states. Owner: Tommy.
