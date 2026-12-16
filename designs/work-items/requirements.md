# Typed, structured and linked work items: requirements

| Fact | Value |
| --- | --- |
| Status | Proposed, 16 Dec 2026 |
| Item | [#317](https://github.com/tjentic/tjentic/issues/317) |
| Design | [design.md](design.md) |

### In 30 seconds

- Every item TJ creates has a type, its type's sections and its links, rendered natively in GitHub Issues and Azure Boards.
- The project's selected convention declares that shape; with none, TJ's minimal shape.
- One set of TJ tools creates, views, updates and links items, the same in Claude and Codex.

---

## 1. The problem

- On 4 Dec 2026 TJ filed #289, #291, #292, #308 to #312 and #316 from a title and one paragraph each: no type, no acceptance criteria, no links. Tommy couldn't triage them: "actually make it proper like Azure DevOps".
- On 5 Dec 2026 a session filed three standalone issues that belonged to existing features, on a tracker already past 240 open issues.
- Agents format views and updates themselves through `gh` or the Azure CLI, and an employer's process may need a different shape.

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
3. A missing label or a forbidden link is refused before sending, and so is an item with no link where its type needs one, naming the closest open features.
4. A bug related to a feature, and a feature depending on another, show those links natively where the tracker has them.
5. Viewing returns type, title, sections, labels, links, state and URL in one form for both trackers.
6. Updating and linking follow the creation rules, and are refused where the project hasn't allowed changes.
7. A repository naming a convention gets its shape; one naming none gets TJ's minimal shape.
8. Claude and Codex list the same item tools with the same schemas.
9. `tj review` files its findings typed, and still finds them again.
10. A lost reply retried after a shape change finds the first item instead of making a second.

---

## 7. Blast radius and proposed level

Full: agents may change items they didn't create (control), other publishers write the shape format and agents read the tools across releases (dependents), and the store's schema changes for every installation.

---

## 8. Links

The [vision](../../VISION.md#3-principles)'s rules that standards are optional and TJ works in any repository, and [items today](../../docs/items/README.md).

---

## 9. Open questions

- [ ] With no convention named, should a repository get TJ's minimal shape, or `dev:work-items`, as you said on 4 Dec? Owner: Tommy. *Recommendation:* the minimal shape, because TJ names no standard; one line in a repository selects dev's.
- [ ] dev's types and sections; the design proposes Epic, Feature, Story, Task and Bug, with every Story, Task and Bug linked to what it belongs to. Owner: Tommy.
- [ ] Whether updating should later move items through workflow states. Owner: Tommy.
