"""Name the terminal tab of a handoff: a short reference and a phrase, never a URL."""

from pathlib import Path

from tjentic.references import (
    Reference,
    find_references,
    is_reference,
)
from tjentic.title import KITTY_RESERVED, contains_url
from tjentic.tracker import github_repositories

MAX_LENGTH = 70
_ELLIPSIS = "…"
FALLBACK_TITLE = "Handoff"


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


def title_for_item(root: Path, name: str, stored: str | None) -> str:
    """The title of the tab for the item `name`, which the user named as typed.

    A GitHub item is its short reference and then the phrase stored with it. The
    tracker's own title is too long for a tab, so without a stored phrase the
    reference stands alone. Other work uses the title stored with it.
    """
    if is_reference(name):
        references = find_references(name, github_repositories(root))
        if len(references) == 1:
            short = short_reference(next(iter(references)))
        else:
            short = FALLBACK_TITLE if contains_url(name) else name.strip()
        # A title that already leads with this item's reference shows it once.
        return f"{short} {stored.removeprefix(short + ' ')}" if stored else short
    if stored:
        return truncate(stored)
    # An item from before titles were stored: its text, unless that holds a URL.
    unusable = contains_url(name) or truncate(name) == KITTY_RESERVED
    return FALLBACK_TITLE if unusable else truncate(name)
