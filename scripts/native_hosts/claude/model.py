"""Stream a tool call or final text using Claude's Messages protocol."""

from uuid import uuid4


def events(
    tool: str, call: str | None, arguments: str
) -> list[tuple[str, dict[str, object]]]:
    if call:
        block = {
            "type": "tool_use",
            "id": call,
            "name": f"mcp__tj_watch__{tool}",
            "input": {},
        }
        delta = {"type": "input_json_delta", "partial_json": arguments}
    else:
        block = {"type": "text", "text": ""}
        delta = {"type": "text_delta", "text": "Done."}
    message = {
        "id": f"msg_{uuid4().hex}",
        "type": "message",
        "role": "assistant",
        "model": "claude-fixture",
        "content": [],
        "stop_reason": None,
        "usage": {"input_tokens": 1, "output_tokens": 0},
    }
    return [
        ("message_start", {"message": message}),
        ("content_block_start", {"index": 0, "content_block": block}),
        ("content_block_delta", {"index": 0, "delta": delta}),
        ("content_block_stop", {"index": 0}),
        (
            "message_delta",
            {
                "delta": {"stop_reason": "tool_use" if call else "end_turn"},
                "usage": {"output_tokens": 1},
            },
        ),
        ("message_stop", {}),
    ]
