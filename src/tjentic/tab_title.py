"""Name the terminal tab of a handoff: a short reference and a title, never a URL."""

import re
import subprocess
from pathlib import Path

from tjentic.errors import TjenticError
from tjentic.references import (
    Reference,
    find_references,
    is_reference,
)
from tjentic.tracker import github_repositories, issue_title

MAX_LENGTH = 70
_ELLIPSIS = "…"
_URL = re.compile(r"[a-z][a-z0-9+.-]*://|\bwww\.|\bgithub\.com/", re.IGNORECASE)
NEEDS_TITLE = (
    "A task without a tracker item needs --title TITLE, a short name for its tab."
)


def contains_url(text: str) -> bool:
    return _URL.search(text) is not None


def checked_title(title: str) -> str:
    """The caller's tab title, or an error if it is empty or holds a URL."""
    title = " ".join(title.split())
    if not title:
        raise TjenticError(NEEDS_TITLE)
    if contains_url(title):
        raise TjenticError("A tab title is a short name, not a URL.")
    return title


def truncate(text: str, limit: int = MAX_LENGTH) -> str:
    """Cut `text` at a word boundary so it fits `limit` characters, marking the cut."""
    text = " ".join(text.split())
    if len(text) <= limit:
        return text
    budget = limit - len(_ELLIPSIS)
    kept = text[:budget]
    if text[budget] != " ":
        # The cut falls inside a word: drop it, unless it is the only word.
        kept = kept.rpartition(" ")[0] or kept
    return kept.rstrip() + _ELLIPSIS


def short_reference(reference: Reference) -> str:
    return f"{reference.repository.name}#{reference.number}"


def tab_title(root: Path, name: str, stored: str | None) -> str:
    """The title of the tab for the item `name`, which the user named as typed.

    A GitHub item is its short reference and its title. If GitHub can't be read the
    short reference stands alone. Other work uses the title stored with it.
    """
    if is_reference(name):
        references = find_references(name, github_repositories(root))
        if len(references) == 1:
            reference = next(iter(references))
            try:
                found = issue_title(reference)
            except (OSError, subprocess.SubprocessError):
                found = None
            short = short_reference(reference)
            return truncate(f"{short} {found}") if found else short
        return name.strip() if not contains_url(name) else "Handoff"
    if stored:
        return truncate(stored)
    # An item from before titles were stored: its text, unless that holds a URL.
    return "Handoff" if contains_url(name) else truncate(name)
