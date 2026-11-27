from pathlib import Path

import pytest

from tjterm.codex import Session
from tjterm.errors import TjtermError


@pytest.mark.parametrize("value", [10**40, True, "yesterday"])
def test_invalid_history_dates_are_reported(tmp_path: Path, value: object) -> None:
    metadata = {
        "id": "019a0000-0000-7000-8000-000000000001",
        "cwd": str(tmp_path),
        "updatedAt": value,
    }
    with pytest.raises(TjtermError, match="timestamp"):
        Session.from_thread(metadata)
