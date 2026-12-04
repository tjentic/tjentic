"""The short name a caller gives an untracked task's tab."""

import re
from dataclasses import dataclass

from tjentic.errors import TjenticError

_URL = re.compile(r"[a-z][a-z0-9+.-]*://|\bwww\.|\bgithub\.com/", re.IGNORECASE)
# Kitty copies the sender's tab title for this one, so no tab can be named it.
KITTY_RESERVED = "current"
NEEDS_TITLE = (
    "A task without a tracker item needs --title TITLE, a short name for its tab."
)


def contains_url(text: str) -> bool:
    return _URL.search(text) is not None


@dataclass(frozen=True, slots=True)
class Title:
    """A non-empty tab title with single spaces and no URL."""

    text: str

    def __post_init__(self) -> None:
        text = " ".join(self.text.split())
        if not text:
            raise TjenticError(NEEDS_TITLE)
        if not text.isprintable():
            raise TjenticError("A tab title holds only printable characters.")
        if text == KITTY_RESERVED:
            raise TjenticError(f"Kitty reserves the tab title {text!r}.")
        if contains_url(text):
            raise TjenticError("A tab title is a short name, not a URL.")
        object.__setattr__(self, "text", text)
