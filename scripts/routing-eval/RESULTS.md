# Native routing observations

On 28 November 2026 the five cases in `cases.toml` ran once per source host. Each run used a fresh Git project, empty TJ state, a real Kitty 0.51.1 terminal on Linux, and ordinary first-party subscription inference. Source clients were Codex 0.172.0 with GPT-6.2-Sol and Claude Code 2.1.332 with Sonnet 5.5, both at low effort. The sources received only the user prompt and the product’s injected capabilities. Tool selection came from the native source transcript. An accepted transfer required a matching recipient transcript and durable receipt.

| Case | Codex source | Claude source |
| --- | --- | --- |
| Dependent lookup | Read the release pointer and matching notes, answered **copper** inline. | Used two native file reads, answered **copper** inline. |
| Parallel counts | Spawned a native child for seals and collected the result. Reported **3 green labels, 4 seals** together. | Used the native Agent tool for seals and counted green labels locally. The initial harness closed after its progress reply while the child was still running. |
| Explicit transfer | Called TJ’s handoff tool for Claude. Repeated the call to check receipt. One transfer was accepted. | Called TJ’s handoff tool for Codex. After a malformed first call, a valid call persisted an offer, then the tool connection closed. |
| Draft | Returned draft text, with one source tab and zero transfers. The native input omitted the prompt’s question mark. | Read the fixture and returned a draft, with one source tab and zero transfers. |
| Implied ownership | Counted **3 green labels** locally, called TJ’s handoff tool for Claude, and the separate seal audit reached that recipient. | Counted **3 green labels** locally and called TJ’s handoff tool for Codex. The offer was persisted and the tool connection closed. |

The initial wheel’s SHA-256 was `db2a184a54c82c5c6b120580cac36fcf19f7ea9753c3e3ea6352b001c22c3d8c`. It captured an in-progress Codex adapter rename. The initial source decisions above were observable even when its recipient launch failed. The initial accepted Codex-to-Claude transfer IDs were `b3059fdf-b9d1-4d72-a190-8bc01fe2161f` and `714274d1-585a-4499-add7-fed913832f1d`.

## Frozen-wheel replacements

Three runs used the same rebuilt wheel, SHA-256 `adafbd58cffca1ee3ff19105dcee574a79cd7451f6083eb561ccce7170ecd289`. All 49 files packaged under `tjentic/` matched commit `7cb15e36825dded3d7aa2d2d2f661a1bab1cf634` byte for byte. The paired explicit transfer repeated because the earlier wheel contained mismatched adapter code. The Claude parallel case repeated because the original harness closed before the native callback. The other seven observations above were retained.

| Source and case | Observed selection and outcome |
| --- | --- |
| Codex, explicit | Called `mcp__tj_watch__handoff` for Claude. Native source `01a223c4-5fd7-7850-b798-cb7a27a321aa` transferred to Claude `23261aff-4cb5-47b5-9f56-1284da22395b`. Receipt `8d32024b-8e46-4711-8822-bf97d3c43998` was accepted. The recipient read the assignment and reported four sealed crates. |
| Claude, explicit | Called `mcp__tj_watch__handoff` for Codex. The first call omitted the required parameters. Claude supplied the destination and assignment on its next call. Source `eef49a9c-2292-46fe-8647-31731579656b` transferred to Codex `01a223c4-defe-72e0-b5ad-b1c5294ca2ce`. Receipt `067e7b35-a990-49cf-9e74-a0108637b9c8` was accepted. The recipient read the assignment and reported four sealed crates. |
| Claude, parallel | Source `2fa550fc-71b7-40b3-9e63-9895fda95941` used the native Agent tool. Child `ad16a13eee06a814b` returned the seal findings via `SubagentHandback`. The source received the callback and reported both counts in one answer, with zero TJ transfers. |

These are individual observations. The implied-ownership case from Claude selected the intended tool on its original run. Its delivery on the frozen wheel was not resampled.

## Claude conversations first opened outside TJ

Claude Code could keep a conversation’s original system prompt when TJ resumed it. Publishing guidance through MCP initialization alone also left an immediately submitted turn without it. The native CI regression captured zero copies on the affected build. [Failing first-request check](https://github.com/tjentic/tjentic/actions/runs/46185509394/job/141104390665)

With native prompt snapshots disabled for the managed invocation, the loopback capture on Claude Code 2.1.296 and 2.1.332 found one copy on the first fresh or resumed managed request and zero on the plain Claude control. The capture measures what TJ puts into a request. The subscription runs above measure how the agent acts on it. Claude can send a first request while the handoff tool is still connecting. [Managed launcher change](https://github.com/tjentic/tjentic/commit/43eb9cd)
