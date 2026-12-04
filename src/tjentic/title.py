"""The few words a caller gives to say what a tab's work is."""

import re
from dataclasses import dataclass

from tjentic.errors import TjenticError
from tjentic.references import is_reference

_URL = re.compile(r"[a-z][a-z0-9+.-]*://|\bwww\.|\bgithub\.com/", re.IGNORECASE)
# A reference such as `tjentic#150`, which may lead a title.
_LEADING_REFERENCE = re.compile(r"(?:[\w.-]+/)?[\w.-]*#\d+:?\s+")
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


def phrase_of(text: str) -> str:
    """The words of a title, without a reference that leads them."""
    leading = _LEADING_REFERENCE.match(text)
    return text[leading.end() :] if leading else text


@dataclass(frozen=True, slots=True)
class Title:
    """A short phrase with single spaces and no URL, which a reference may lead."""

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
        phrase = phrase_of(text)
        if is_reference(phrase):
            raise TjenticError(
                "A tab title says what the work is, not only its number."
            )
        if len(phrase.split()) > MAX_WORDS or len(phrase) > MAX_LENGTH:
            raise TjenticError(
                f"A tab title is at most {MAX_WORDS} words and {MAX_LENGTH} "
                "characters, not counting a leading reference."
            )
        object.__setattr__(self, "text", text)
