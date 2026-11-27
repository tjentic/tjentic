import asyncio
from pathlib import Path
from unittest.mock import AsyncMock, MagicMock

import pytest

from tjterm.errors import TjtermError
from tjterm.sessions.codex import Codex, Model, Session, receipt


@pytest.mark.allow_hosts(["127.0.0.1"])
def test_model_resolves_current_release_in_each_family(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    client = Codex(MagicMock(), MagicMock())
    request = AsyncMock(
        side_effect=[
            {
                "data": [{"model": "gpt-6.9-sol"}, {"model": "gpt-6.1-terra"}],
                "nextCursor": "next",
            },
            {
                "data": [
                    {"model": "gpt-6.10-sol"},
                    {"model": "gpt-6.10-astra"},
                    {"model": "gpt-6.2-terra"},
                    {"model": "gpt-6-luna"},
                    {"model": "gpt-9"},
                ],
            },
        ],
    )
    monkeypatch.setattr(client, "request", request)

    async def lookup() -> None:
        assert await client.model(Model.SOL) == "gpt-6.10-sol"
        assert await client.model(Model.ASTRA) == "gpt-6.10-astra"
        assert await client.model(Model.TERRA) == "gpt-6.2-terra"
        assert await client.model(Model.LUNA) == "gpt-6-luna"

    asyncio.run(lookup())
    assert request.await_count == 2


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
