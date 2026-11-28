"""Stream a tool call or final text using Codex's Responses protocol."""

from uuid import uuid4


def events(
    tool: str, call: str | None, arguments: str
) -> list[tuple[str, dict[str, object]]]:
    identity = uuid4().hex
    if call:
        item = {
            "type": "function_call",
            "id": f"fc_{identity}",
            "call_id": call,
            "namespace": "mcp__tj_watch",
            "name": tool,
            "arguments": arguments,
        }
    else:
        item = {
            "type": "message",
            "id": f"msg_{identity}",
            "role": "assistant",
            "content": [{"type": "output_text", "text": "Done."}],
        }
    response = {
        "id": f"resp_{identity}",
        "object": "response",
        "status": "completed",
        "output": [item],
        "usage": {"input_tokens": 1, "output_tokens": 1, "total_tokens": 2},
    }
    return [
        (
            "response.created",
            {"response": {**response, "status": "in_progress", "output": []}},
        ),
        ("response.output_item.added", {"output_index": 0, "item": item}),
        ("response.output_item.done", {"output_index": 0, "item": item}),
        ("response.completed", {"response": response}),
    ]
