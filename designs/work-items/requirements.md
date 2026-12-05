# Typed, structured and linked work items: requirements

| Fact | Value |
| --- | --- |
| Status | Proposed, 4 Dec 2026. Tommy accepts this page first. |
| Item | [#317](https://github.com/tjentic/tjentic/issues/317); [#316](https://github.com/tjentic/tjentic/issues/316) is a Feature written by hand in this shape |
| Decided | Tommy, 4 Dec 2026: items told apart at a glance; rules that hold for any tracker; tracker-specific parts in TJ, not prose; a bug linked to the feature or story it affects is normal; the shape comes from the project's selection, as the review procedure does, and a company's convention can replace dev's; one set of TJ tools for both clients: create, update, view and link. He also said "dev:work-items is the default", which goal 2 departs from ([open questions](#9-open-questions)). |
| Design | [design.md](design.md) |

### In 30 seconds

- Every item TJ creates has a type, its type's sections and its links, rendered natively in GitHub Issues and Azure Boards.
- The project's selected convention declares that shape; with none, TJ's minimal shape.
- One set of TJ tools creates, views, updates and links items, the same in Claude and Codex.

---

## 1. The problem

On 4 Dec 2026 TJ filed #289, #291, #292, #308 to #312 and #316 from a title and one paragraph each: no type, no acceptance criteria, no links. Tommy couldn't triage them: "actually make it proper like Azure DevOps". `dev:work-items` never says what an item contains, agents format views and updates themselves through `gh` or the Azure CLI, and an employer's process may need a different shape.

---

## 2. Who it's for

Anyone going through a project's items, starting with Tommy; agents in `tj claude` and `tj codex`; publishers of standards plugins, who declare a shape; and `tj review`, which files findings as items.

---

## 3. Goals

1. **Told apart at a glance:** the tracker's own type field, and each type's sections in one order under the same headings.
2. **Per project:** the selected convention declares types, required sections and fields, and allowed links; none selected gives TJ's minimal shape.
3. **Same for every tracker:** one request makes an equivalent item in GitHub Issues and Azure Boards, in each one's native types, fields and links.
4. **Refused before sending:** no type, a missing required part, a label the tracker lacks, or a link the shape forbids.
5. **Links:** a parent, related items and items it depends on.
6. **One set of tools** with the same names and inputs in Claude and Codex, and `tj item` commands with the same rules.

---

## 4. Non-goals

Creating types, labels or fields in a tracker; judging content beyond required parts; reshaping old items; boards, sprints, assignees, priority and Projects fields; workflow states; removing links; other trackers.

---

## 5. Constraints

- Every tool works with no plugin selected, on every Azure process and every GitHub owner that keeps GitHub's default issue types.
- No branch an agent edits, or pull request it opens, grants the right to change items or, where a remote exists, changes the shape.
- No client hooks. Azure DevOps Services and Server; Linux, macOS and Windows.
- A create happens once, even if the shape changes before a retry.
- What a tracker can't represent natively is a recorded gap.
- Changing an existing item is a permission of its own, per tracker.

---

## 6. Done when

1. A create with no type, or missing a required section or field, is refused naming what's missing, and nothing reaches the tracker.
2. GitHub shows the issue type and the sections as headings in order; Azure shows the work item type and each section in its field.
3. A missing label or a forbidden link is refused before sending.
4. A bug related to a feature, and a feature depending on another, show those links natively where the tracker has them.
5. Viewing returns type, title, sections, labels, links, state and URL in one form for both trackers.
6. Updating and linking follow the creation rules, and are refused where the project hasn't allowed changes.
7. A repository naming a convention gets its shape; one naming none gets TJ's minimal shape.
8. Claude and Codex list the same item tools with the same schemas.
9. `tj review` files its findings typed, and still finds them again.
10. A lost reply retried after a shape change finds the first item instead of making a second.

---

## 7. Blast radius and proposed level

Full, because:
- the Rust core's item types and TJ's store schema change (this repository's floors);
- agents and other publishers read the tools, commands and shape format across releases (B2);
- `dev:work-items` reaches every session through its pin (B4);
- agents may change items they didn't create (B5).

---

## 8. Links

[Vision](../../VISION.md): standards optional; a repository names the procedure TJ applies; TJ works in any repository. [Rust-only design](../rust-only/design.md); [configuration convention](https://github.com/tjentic/dev-standards/blob/main/plugins/dev/skills/conventions/configuration/SKILL.md); [review gate](../review-gate/design.md); [items today](../../docs/items/README.md); [#255](https://github.com/tjentic/tjentic/issues/255), the audit of `dev:work-items`' rules.

---

## 9. Open questions

- [ ] With no convention named, TJ's minimal shape rather than `dev:work-items`, as said on 4 Dec; the design's [decision on the default shape](design.md#3-decisions-for-tommy), D2, gives the reasons. Owner: Tommy.
- [ ] dev's types and sections; the design proposes Epic, Feature, Story, Task and Bug. Owner: Tommy.
- [ ] Whether updating should later move items through workflow states. Owner: Tommy.
