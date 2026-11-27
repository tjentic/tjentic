from pathlib import Path

import pytest

from tjterm.errors import TjtermError
from tjterm.sessions.codex import Session, receipt


@pytest.mark.parametrize("value", [10**40, True, "yesterday"])
def test_invalid_history_dates_are_reported(tmp_path: Path, value: object) -> None:
    metadata = {
        "id": "019a0000-0000-7000-8000-000000000001",
        "cwd": str(tmp_path),
        "updatedAt": value,
    }
    with pytest.raises(TjtermError, match="timestamp"):
        Session.from_thread(metadata)


def test_delivery_requires_matching_user_turn_and_completed_reply() -> None:
    user = {"type": "userMessage", "content": [{"type": "text", "text": "check A"}]}
    reply = {"type": "agentMessage", "text": "check B"}
    items = [user, reply]
    assert receipt([{"status": "completed", "items": items}], "check A") == "check B"
    assert receipt([{"status": "completed", "items": items}], "check B") is None
    with pytest.raises(TjtermError, match="interrupted"):
        receipt([{"status": "interrupted", "items": items}], "check A")
