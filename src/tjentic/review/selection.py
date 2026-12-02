"""The plugins, conventions and review procedure that apply at a pull request's head."""

from __future__ import annotations

import tomllib
from collections.abc import Mapping
from dataclasses import dataclass
from pathlib import Path
from typing import Self

from tjentic.errors import TjenticError
from tjentic.plugins.startup import Installation

CONFIG = ".tjentic/config.toml"


@dataclass(frozen=True, slots=True)
class Procedure:
    """A task skill that a review follows, named `<plugin>:<skill>`."""

    name: str
    text: str


@dataclass(frozen=True, slots=True)
class Plugin:
    identity: str
    revision: str


@dataclass(frozen=True, slots=True)
class Standards:
    plugins: tuple[Plugin, ...]
    conventions: str
    procedure: Procedure | None


@dataclass(frozen=True, slots=True)
class Choice:
    """The procedures a repository names in its committed TJ settings."""

    review: str | None = None
    documents: str | None = None

    @classmethod
    def read(cls, text: str | None) -> Self:
        """Read `review` and `review-documents`, the settings of the base branch."""
        if text is None:
            return cls()
        try:
            document = tomllib.loads(text)
        except tomllib.TOMLDecodeError as error:
            raise TjenticError(f"Cannot read {CONFIG}: {error}") from error
        return cls(
            _procedure_name(document.get("review")),
            _procedure_name(document.get("review-documents")),
        )

    def procedure(self, documentation_only: bool) -> str | None:
        return (self.documents or self.review) if documentation_only else self.review


def _procedure_name(value: object) -> str | None:
    if value is None:
        return None
    if not isinstance(value, str) or ":" not in value:
        raise TjenticError(
            f"{CONFIG} must name a review procedure as plugin:skill, "
            f"such as review = 'dev:review', not {value!r}."
        )
    return value


def body(contents: str) -> str:
    """A skill's text without its frontmatter.

    Frontmatter is the lines from a first line of exactly `---` to the next such line.
    Without a closing line, the text is kept whole.
    """
    lines = contents.removeprefix("﻿").replace("\r\n", "\n").split("\n")
    if lines[0] == "---" and "---" in lines[1:]:
        lines = lines[lines.index("---", 1) + 1 :]
    return "\n".join(lines).strip()


def _plugin_name(identity: str) -> str:
    return identity.partition("@")[0]


def _conventions(installs: Mapping[str, Installation]) -> str:
    tagged = []
    for identity in sorted(installs, key=_plugin_name):
        folder = installs[identity].root / "skills" / "conventions"
        for path in sorted(folder.glob("*/SKILL.md")):
            text = body(_read(path))
            if text:
                name = f"{_plugin_name(identity)}:{path.parent.name}"
                tagged.append(f'<convention name="{name}">\n{text}\n</convention>')
    return "\n\n".join(tagged)


def _read(path: Path) -> str:
    try:
        return path.read_text(encoding="utf-8")
    except (OSError, UnicodeDecodeError) as error:
        raise TjenticError(f"Cannot read {path}: {error}") from error


def _procedure(name: str, installs: Mapping[str, Installation]) -> Procedure:
    plugin, _, skill = name.partition(":")
    owners = [identity for identity in installs if _plugin_name(identity) == plugin]
    if len(owners) != 1:
        raise TjenticError(
            f"{CONFIG} names the review procedure {name}, but this repository "
            f"doesn't select the {plugin} plugin."
        )
    found = sorted(installs[owners[0]].root.glob(f"skills/*/{skill}/SKILL.md"))
    if len(found) != 1:
        raise TjenticError(
            f"{CONFIG} names the review procedure {name}, which {owners[0]} "
            "doesn't hold exactly once."
        )
    return Procedure(name, body(_read(found[0])))


def at_head(
    installs: Mapping[str, Installation], choice: Choice, documentation_only: bool
) -> Standards:
    """What applies to a review, from the installs a session at the head loads.

    `standards.verified` gives those installs, each checked against its pin: the
    default branch's selection, plus what the head adds.
    """
    name = choice.procedure(documentation_only)
    return Standards(
        tuple(
            Plugin(identity, installs[identity].revision)
            for identity in sorted(installs)
        ),
        _conventions(installs),
        _procedure(name, installs) if name else None,
    )
