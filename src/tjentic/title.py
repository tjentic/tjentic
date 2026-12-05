"""The few words a caller gives to say what a tab's work is."""

import re
from dataclasses import dataclass

from tjentic.errors import TjenticError
from tjentic.references import is_reference

_URL = re.compile(r"[a-z][a-z0-9+.-]*://|\bwww\.|\bgithub\.com/", re.IGNORECASE)
# So a tab can show the whole phrase.
MAX_WORDS = 6
MAX_LENGTH = 32
# Kitty copies the sender's tab title for this one, so no tab can be named it.
KITTY_RESERVED = "current"
NEEDS_TITLE = (
    "This handoff needs --title TITLE, a few words saying what the work is, for its "
    "tab."
)


def contains_url(text: str) -> bool:
    return _URL.search(text) is not None


@dataclass(frozen=True, slots=True)
class Title:
    """A short phrase with single spaces and no URL."""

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
        if is_reference(text) or text.isdecimal():
            raise TjenticError(
                "A tab title says what the work is, not only its number."
            )
        if len(text.split()) > MAX_WORDS or len(text) > MAX_LENGTH:
            raise TjenticError(
                f"A tab title is at most {MAX_WORDS} words and {MAX_LENGTH} "
                "characters. TJ puts a GitHub item's reference before it."
            )
        object.__setattr__(self, "text", text)
