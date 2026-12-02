import os

import pytest
from fake_forge import URL, Forge, git

from tjentic.errors import TjenticError
from tjentic.review.checkout import (
    Candidate,
    changed_paths,
    checkout,
    fetch,
    read_at,
    require_unchanged,
)
from tjentic.review.findings import ReviewIncompleteError


def test_candidate_refuses_a_short_commit() -> None:
    with pytest.raises(TjenticError, match="not a full commit ID"):
        Candidate("abc", "d" * 40)


def _candidate(forge: Forge) -> Candidate:
    return fetch(forge.other, URL, 7, forge.base, forge.head, forge.environment)


def test_fetch_takes_the_merge_base_with_the_base_branch(forge: Forge) -> None:
    candidate = _candidate(forge)

    assert candidate.head == forge.head
    assert candidate.merge_base == git(
        forge.clone, "merge-base", forge.base, forge.head
    )
    assert candidate.merge_base != forge.base


def test_checkout_is_removed_even_when_the_review_fails(forge: Forge) -> None:
    candidate = _candidate(forge)
    folder = forge.root / "reviews" / "one"

    with (
        pytest.raises(RuntimeError, match="stop"),
        checkout(forge.other, candidate, folder, forge.environment) as worktree,
    ):
        assert git(worktree, "rev-parse", "HEAD") == forge.head
        assert sorted(changed_paths(worktree, candidate, forge.environment)) == [
            "app.py",
            "feature.py",
        ]
        raise RuntimeError("stop")

    assert not folder.exists()
    assert str(folder) not in git(forge.clone, "worktree", "list")


def test_require_unchanged_refuses_a_written_checkout(forge: Forge) -> None:
    candidate = _candidate(forge)
    with checkout(
        forge.other, candidate, forge.root / "reviews" / "two", forge.environment
    ) as worktree:
        require_unchanged(worktree, candidate, forge.environment)
        (worktree / "stray.txt").write_text("x\n", encoding="utf-8")
        with pytest.raises(ReviewIncompleteError, match="changed the checkout"):
            require_unchanged(worktree, candidate, forge.environment)


def test_read_at_gives_none_for_a_missing_file(forge: Forge) -> None:
    assert (
        read_at(forge.other, forge.base, ".tjentic/config.toml", forge.environment)
        is None
    )
    assert read_at(forge.other, forge.base, "README.md", forge.environment) == "demo"


def test_fetch_uses_the_repository_url_not_the_remote(forge: Forge) -> None:
    git(forge.clone, "remote", "set-url", "origin", os.fspath(forge.root / "missing"))

    assert _candidate(forge).head == forge.head
