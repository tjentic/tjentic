# Complete Codex reviews when one input is too large

| Fact | Value |
| --- | --- |
| Status | Accepted by Tommy on 29 December 2026 at [da6ad05](https://github.com/tjentic/tjentic/blob/da6ad054c59d7938401ca9c68063b53b06f2270a/designs/codex-review-inputs/requirements.md), after implementation began |
| Item | [#881](https://github.com/tjentic/tjentic/issues/881) |
| Level | Full. One change to how TJ verifies coverage can affect whether a pull request passes the [review gate](../review-gate/requirements.md) (B5). |

**In 30 seconds**

- Both passes must review the same complete change.
- The standards turn has a character limit even when the change fits the model.
- TJ must refuse a verdict if it cannot verify the input.

## 1. What the author gets

```mermaid
sequenceDiagram
    participant A as Author
    participant T as TJ
    participant N as Native Codex reviewer
    participant S as Standards reviewer
    A->>T: Review #872 at 04d46726
    T->>N: Send 1,081,902 characters of change plus instructions
    N-->>T: Return the native review
    T->>S: Send the same change, native findings and applicable standards
    S-->>T: Return findings and coverage
    T-->>A: Report the verdict or explain what prevented a complete review
```

TJ keeps the [two isolated passes](../review-gate/design.md#22-the-reviewer) and [the range each round reads](../re-reviews/design.md#41-what-a-round-reads). This work changes neither reviewer selection nor merge authority. It grants no additional tools, files or credentials.

---

## 2. What breaks

Authors using Codex need both review passes on the same commit, even for large changes. Codex 0.172.0 accepts at most 1,048,576 Unicode characters in a single standards turn. Splitting that turn into several text fields still counts them together.

In a local test with the pinned client and a simulated model, the diff and changed files alone produced these inputs, before adding the review instructions or standards.

| Pull request and head | Characters | UTF-8 bytes | Single standards turn |
| --- | ---: | ---: | --- |
| [#857](https://github.com/tjentic/tjentic/pull/857) at `87b608ba` | 1,870,789 | 1,870,945 | Refused before the model request |
| [#872](https://github.com/tjentic/tjentic/pull/872) at `04d46726` | 1,081,902 | 1,082,148 | Refused before the model request |
| [#873](https://github.com/tjentic/tjentic/pull/873) at `6e098df1` | 303,572 | 303,572 | Received intact |

---

## 3. Done when

- Both large cases reach the model intact when its context permits. The smaller case still works in one standards turn. Verify each pass independently against the frozen change, including changed files, deletions and any required binary renderings. The second pass also receives the native result, earlier findings, applicable procedures and every selected convention.
- Check 1,048,576 and 1,048,577 characters with ASCII, accented letters and four-byte characters. Report client input limits separately from TJ's byte budget and the model's context limit.
- Only a standards pass expecting earlier input may count matching messages before the turn starts. Verify their exact content, order, thread and origin. Require the final input and answer on the requested turn. Other calls still reject unexpected early messages.
- Missing, duplicated, reordered, shortened or foreign input, an early answer, actual context compaction or an incomplete pass can never yield success. A history identifier alone proves neither compaction nor delivery. A changed head invalidates the result.
- If TJ cannot prove coverage, it names the affected pass, the reason and a next step, such as splitting the change. It never silently drops context, switches accounts or publishes a passing status for partial work.

---

## 4. Open questions

None for the author. The design must show how TJ verifies delivery within the selected model's capacity on each supported platform.
