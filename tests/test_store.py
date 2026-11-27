from pathlib import Path

import pytest

from tjterm.errors import TjtermError
from tjterm.workflows.store import claim


def test_claim_releases_item_without_blocking_independent_work(tmp_path: Path) -> None:
    with (
        claim(tmp_path, "widgets"),
        claim(tmp_path, "other"),
        pytest.raises(TjtermError, match="busy"),
        claim(tmp_path, "widgets"),
    ):
        pytest.fail("same item had two foreground workers")
    with claim(tmp_path, "widgets"):
        pass
