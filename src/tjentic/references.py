"""Find the GitHub issues and pull requests that a piece of text names.

Only these forms are matched, in any letter case:

- a URL: `https://github.com/OWNER/REPO/issues/N` or `.../pull/N`, with or without
  the scheme or `www.`, or `https://api.github.com/repos/OWNER/REPO/issues/N` or
  `.../pulls/N`;
- `OWNER/REPO#N`;
- `REPO#N`, which names a selected repository with that name;
- `#N`, which names every selected repository.

Prose such as "issue 150" is not matched.
"""

import re
from collections.abc import Sequence
from dataclasses import dataclass


@dataclass(frozen=True, slots=True)
class Repository:
    """A GitHub repository, in lower case because GitHub ignores case in names."""

    owner: str
    name: str


@dataclass(frozen=True, slots=True)
class Reference:
    """One GitHub issue or pull request, which share a number sequence."""

    repository: Repository
    number: int


_REFERENCE = re.compile(
    r"""
    (?<![\w.-])(?:https?://)?
        (?:(?:www\.)?github\.com/|api\.github\.com/repos/)
        (?P<url_owner>[\w.-]+)/(?P<url_name>[\w.-]+)
        /(?:issues|pulls?)/(?P<url_number>\d+)\b
    |
    (?<![\w/.-])
        (?:(?:(?P<owner>[\w.-]+)/)?(?P<name>[\w.-]+))?
        \#(?P<number>\d+)\b
    """,
    re.VERBOSE | re.IGNORECASE,
)


def mentions_reference(text: str) -> bool:
    """Whether `text` contains any reference."""
    return _REFERENCE.search(text) is not None


def is_reference(text: str) -> bool:
    """Whether `text` is one reference and nothing else, ignoring outer spaces."""
    return _REFERENCE.fullmatch(text.strip()) is not None


def find_references(text: str, repositories: Sequence[Repository]) -> set[Reference]:
    """Every issue or pull request that `text` names.

    `repositories` are those the project's tracker selects, which `#N` and `REPO#N`
    refer to. A `REPO#N` that no selected repository fits names nothing.
    """
    found: set[Reference] = set()
    for match in _REFERENCE.finditer(text):
        if match["url_number"]:
            number = int(match["url_number"])
            named = [Repository(match["url_owner"].lower(), match["url_name"].lower())]
        else:
            number = int(match["number"])
            if match["owner"]:
                named = [Repository(match["owner"].lower(), match["name"].lower())]
            elif match["name"]:
                named = [
                    repository
                    for repository in repositories
                    if repository.name == match["name"].lower()
                ]
            else:
                named = list(repositories)
        found.update(Reference(repository, number) for repository in named)
    return found
