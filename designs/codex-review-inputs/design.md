# Deliver a complete change to Codex

| Fact | Value |
| --- | --- |
| Status | High-level design accepted by Tommy on 29 December 2026 (a68fe8f), after implementation began |
| Scope | [#881](https://github.com/tjentic/tjentic/issues/881) · [Accepted requirements](requirements.md) · [Shared review gate](../review-gate/design.md#22-the-reviewer) |
| Client | Codex 0.172.0 |

**In 30 seconds**

- TJ sends the same frozen change to two isolated reviewers. The native pass uses one request.
- Above 1,048,576 Unicode characters, TJ puts the start of the standards prompt in a fresh private thread and verifies it before sending the rest in one model turn.
- Each complete prompt may use up to 4 MiB of UTF-8. If the model compacts the input or TJ cannot verify it, the review stops.

## 1. How TJ verifies both passes

```mermaid
sequenceDiagram
    participant TJ as Shared review
    participant C as Codex adapter
    participant N as Native review
    participant S as Standards thread
    TJ->>C: #872 at 04d46726, 1,081,902 characters before instructions
    C->>N: One review/start
    N-->>C: Native result
    C-->>TJ: Verified result
    TJ->>C: Standards, earlier findings and native result
    opt Standards prompt exceeds 1,048,576 characters
        C->>S: Earlier text including at least 33,326 characters
        S-->>C: Acknowledgment and exact input events
    end
    C->>S: Final 1,048,576 characters or less and output schema
    S-->>C: Input event, answer and completed turn
    C-->>TJ: Verified answer or error
```

```text
src/review/
  codex.rs                 # Run both passes against the frozen change
  codex/input.rs           # Assemble and bound each prompt
  codex/profile.rs         # Check delivery against a local provider in tests
  codex/server.rs          # Match input and answer to the requested turn
  codex/server/history.rs  # Split text and verify earlier messages
```

```rust
// input.rs
const MAX: usize = 4 * 1024 * 1024;
// server/history.rs
const TURN: usize = 1_048_576;
struct StandardsPrompt<'a>(&'a str);
impl<'a> StandardsPrompt<'a> {
    fn split(self) -> (Vec<&'a str>, &'a str) { … }
}
fn history(&mut self, thread: &str, parts: &[&str], expected: &[Content]) -> Result<(), PassError>;
```

| Decision | Accepted choice and cost |
| --- | --- |
| Review scope | Keep both complete passes. Independent file reviews lose cross-file context. |
| Prompt budget | Refuse an assembled prompt above 4 MiB before sending it. This accommodates a full turn of four-byte characters while bounding memory. Larger changes need splitting. |
| Large inputs | Keep the largest possible final turn to minimise earlier context. A single oversized turn fails before the model request. Putting everything into history caused compaction on #857. |
| Failure | Verify each earlier message in order and the acknowledgment before starting the turn. Stop on missing or altered evidence, early output, compaction or a size refusal. An author may need to split a change. TJ never counts a partial review as a pass. |

---

## 2. A standards prompt one character over the limit

1. For 1,048,577 characters beginning with an emoji, TJ keeps the emoji intact as the first message. It occupies four bytes.
2. TJ waits for the exact echo and acknowledgment on the intended thread. No model turn has started.
3. TJ sends the remaining 1,048,576 characters in one turn. If Codex compacts the input, TJ reports the refusal and the author can split the change.

### 2.1 Protocol boundary

The shared adapter owns the brief, schema and verdict. The [Codex adapter](../../src/review/codex.rs) retains the same frozen material for both passes. Its private protocol changes neither account selection nor the tools available to a reviewer. No new command, permission, persistent data or review status is introduced.

Codex 0.172.0 counts 1,048,576 Unicode characters across all text fields in a standards turn. TJ separately budgets 4 MiB per assembled prompt, enough for a full turn of four-byte characters. This bounds the prompt copied into JSON. The selected model can have a smaller context.

For a long standards prompt, TJ first injects a local marker into a separate empty thread with the same verified settings. This captures the pinned client’s developer messages without sending the change or starting a model turn. The review thread must reproduce those messages exactly. This costs a local client startup and catches extra or altered instructions in the review thread. Both threads rely on the same installed client.

Only the standards pass sends earlier messages through `thread/inject_items`. Require the private thread, the pinned history event shape, exact message order and contents, and acknowledgment before starting the final turn. Confirmation shares the existing 60-second setup limit and cannot extend the remaining pass deadline. A synthetic history ID alone proves nothing. Refuse actual compaction and unknown tools. The ordinary response reader continues to reject unsolicited events. Only a start request can buffer a single turn announcement before its reply. Check the thread and the standards turn ID in either order. Native review announces its own subtask, so the review reply supplies the root ID. Verify the last input against the real turn ID and require the answer on that turn. A retry uses a fresh thread.

---

## 3. Verification and rollout

1. Check both large [examples](requirements.md#2-what-breaks) and a small change against a loopback model. Compare all input bytes and check that native review stays one message. No sign-in is needed.
2. Check both sides of the character limit with one-, two- and four-byte characters. Check the byte budget independently.
3. Exercise history before the final turn and ordinary calls with unexpected history. Reject a missing, duplicated, reordered, foreign or altered message, compaction or an early answer.
4. Keep the existing shared failure and changed-head cases. No failed pass may publish success. Confirm refusals give a next step without echoing private input.

Run the unit tests and the pinned Codex delivery case on Linux and Windows as described in [AGENTS.md](../../AGENTS.md). The loopback case proves delivery to a fixture. A live provider may still refuse the context. Reverting the adapter restores the previous size refusal without migrating any data.

### 3.1 Delivery and failure handling

[PR #893](https://github.com/tjentic/tjentic/pull/893) is in review against `main` and delivers the adapter, tests and documentation together. The adapter needs a separate registration change before users can select it. Clients that cannot confirm delivery report the failed pass to the author. A retry discards the private thread. No shared records need repair and no subscriber or command changes.

<details>
<summary>Rust boundaries and verification</summary>

- The existing adapter registration stays unchanged. The private server module wires its history reader into the standards pass. Native review skips it. Both connections share the same setup deadline and cancellation signal.
- The server decodes `Message` envelopes and `Raw` events. A mismatched `Content` fails with `PassError::Unreadable`. Preparation errors propagate through the adapter as startup failures unless the deadline or cancellation has already stopped the pass.
- The existing review port owns both passes. The Codex adapter owns the wire records, context errors and history comparison. The input reader checks the byte limit before decoding. The server requires the full ordered prefix and acknowledgment before the final turn.
- Malformed messages, missing evidence and timeouts return a pass error. No new panic, domain entity, aggregate, persisted state, migration, event or public interface is needed.
- The existing Serde dependencies decode the client protocol. No new dependency, unsafe code, toolchain, feature or CI change is needed.
- Unit cases exercise Unicode boundaries, order, early output and error reporting. The Git fixture checks complete file and diff inclusion. The pinned app server and loopback provider verify message counts and content without sending private data to a live model.

</details>

---

## 4. Open questions

None. Code read on 29 December 2026. Loopback delivery does not establish a live model’s available context.
