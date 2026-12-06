# Requirements: personal details and heated wording never reach a guarded repository

| Fact | Value |
| --- | --- |
| Status | Proposed, 6 Dec 2026 |
| Level | Full, proposed ([blast radius](#5-blast-radius-and-level)) |
| Item | [#443](https://github.com/tjentic/tjentic/issues/443) |
| Design | [The publication guard design](design.md), written ahead so both pages are ready |

### In 30 seconds

- Agents published the developer's heated wording word for word. Asking them to paraphrase didn't hold, and nothing stops a personal detail going the same way.
- TJ refuses, in code, text that holds a listed personal detail or heated wording, before it is sent to a guarded repository.
- A repository is guarded unless it is private and owned by an account you name as yours. An employer's is always guarded.
- Your list is private: never published, printed or logged.

---

## 1. The problem

| Evidence | What it shows |
| --- | --- |
| By 5 Dec 2026 agents had quoted the developer's frustrated messages, word for word, in public issues of two repositories and a pull request description ([#443](https://github.com/tjentic/tjentic/issues/443)) | An agent copies what it was told into what it publishes, whatever a convention asks |
| An edit history and a commit on a publisher's `main` still hold the wording; only an administrator or GitHub Support can remove them ([#444](https://github.com/tjentic/tjentic/issues/444)) | Editing doesn't take text back, so a check after publishing is too late |
| Sessions load private files that hold personal details, and the same agents write public text | The same mistake can publish a personal detail |

**Who it's for:** the developer, and anyone else who uses TJ, each with their own list; agents, who get a refusal they can act on; an employer and public readers, who never see either kind of text.

---

## 2. Goals

| # | Goal |
| --- | --- |
| G1 | Listed text is refused before it is sent to a guarded repository: in commit messages, the lines a commit adds and the names and addresses on it, branch and tag names, issue and pull request titles and descriptions, comments and reviews. |
| G2 | A refusal names the kind of text, where it is and what to do: reword it, paraphrasing the decision calmly. Neither it nor any log, report or stored record repeats the matched words. |
| G3 | The list is never published. It lives only in a private place you choose, and TJ refuses a public one. |
| G4 | A repository is guarded unless it is private and its owner is an account you named as yours. An employer's repositories and trackers are guarded, and so is one TJ can't classify. |
| G5 | The check is code, with no model call. Once a list is set up, TJ refuses to publish when it can't read it. |
| G6 | Heated wording is refused with no setup, from a built-in list ([Q1](#6-open-questions)). Personal details need your list. |
| G7 | One command shows which ways of publishing are guarded on this machine, and the plan lists each that isn't yet. |

---

## 3. Non-goals and constraints

**Non-goals:** removing what is already published ([#444](https://github.com/tjentic/tjentic/issues/444)); judging tone, so heated text without a listed word passes and the paraphrasing convention stays; stopping an agent that sets out to get round the guard; text sent anywhere but a repository's host; secrets; files that aren't text.

- **Before sending,** never after.
- **The [vision](../../VISION.md#6-what-tj-never-does) holds:** TJ's own interfaces, no hook into a client, no wrapper round `gh` or `git`, no bot identity. An exception is your dated decision.
- **Any repository,** with or without a `.tjentic/` folder. Nothing a repository commits can switch the guard off or hold the list.
- **Both clients, Linux and Windows,** and no paid GitHub plan.

---

## 4. Done when

| # | Check | Goal |
| --- | --- | --- |
| 1 | Creating an item with a listed word in its description, in a public repository's tracker, is refused with the instruction to reword. Nothing is sent, and the refusal doesn't hold the word. Reworded, it is created. | G1, G2 |
| 2 | A push to a public repository is refused when a new commit's message, a line it adds or the branch name holds a listed word. Reworded, it succeeds. | G1 |
| 3 | That push succeeds to a private repository of an account named as yours, and is refused to a private repository of any other owner. | G4 |
| 4 | In a TJ session of each client, an agent's `gh pr create` and `gh issue comment` with a listed word are refused before anything is sent. | G1 |
| 5 | With the list unreachable and no copy on the machine, publishing is refused, saying so. A list in a public repository is refused. | G3, G5 |
| 6 | After those refusals, a search of TJ's output, log, reports and database finds no listed word. | G2, G3 |
| 7 | A built-in heated word in a commit message is refused with no list set up. | G6 |
| 8 | One command lists each way of publishing as guarded or not, with the list's age and size and none of its content. | G7 |

---

## 5. Blast radius and level

**What it is:** a new refusal on every way an agent publishes text, with new modules in the Rust core.

| B1 Reversible | B2 Dependents | B3 Shared data | B4 Reach | B5 Control |
| --- | --- | --- | --- | --- |
| Yes for the code. One line stays in your git settings until it is removed, by hand or by the reverting build. | Every TJ session and push; a new setting and list format | None | Every session at the next update | Yes: what agents may send with your sign-in |

**Level: full.** B5 decides it, and the [vision](../../VISION.md#5-how-work-happens) sets at least full for TJ's gates and the structure of the Rust core.

**Links:** the vision's [principles](../../VISION.md#3-principles), "a mistake TJ could prevent is a TJ gap"; prior art in [what already exists](https://github.com/tjentic/tjentic/pull/453) and the design's [decisions](design.md#3-decisions).

---

## 6. Open questions

- [ ] **Q1. Is the built-in heated wording on for everyone, with no setup?** (owner: Tommy) *Recommendation:* yes, on prose only, and a user's list can let a word through.
- [ ] **Q2. Are your own private repositories exempt from both kinds?** (owner: Tommy) *Recommendation:* yes.

Sources: [#443](https://github.com/tjentic/tjentic/issues/443) and [#444](https://github.com/tjentic/tjentic/issues/444), read 6 Dec 2026; the handoff that asked for these pages, 6 Dec 2026.
