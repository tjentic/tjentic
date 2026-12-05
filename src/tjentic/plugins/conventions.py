"""The conventions put in front of the model: the rules in each selected plugin's
`skills/conventions/`, and never its tasks.

The text matches the Rust core's `domain::standards::Conventions`, which replaces this
module when the Rust launcher starts sessions.
"""

from __future__ import annotations

import hashlib
import os
import re
import tempfile
from collections.abc import Iterable
from dataclasses import dataclass
from itertools import pairwise
from pathlib import Path

from tjentic.errors import TjenticError

__all__ = ["Convention", "Conventions", "ConventionsError"]

# A name goes inside a tag's quoted attribute as `<plugin>:<name>`. A surrogate stands
# for a byte of a folder name that isn't UTF-8.
_NAME = re.compile(r'[^\s"<>:\ud800-\udfff]+')


class ConventionsError(TjenticError):
    """The selected conventions can't be put together or written for a session."""


@dataclass(frozen=True, slots=True)
class Convention:
    """One convention of a plugin: the text of its `SKILL.md` after the frontmatter.

    `name` is the convention's folder, which both clients name the skill by.
    """

    plugin: str
    name: str
    text: str

    def __post_init__(self) -> None:
        for part in (self.plugin, self.name):
            if not _NAME.fullmatch(part):
                raise ValueError(f"{part!r} can't name a convention")

    @classmethod
    def from_skill(cls, plugin: str, name: str, skill: str) -> Convention:
        """The convention whose `SKILL.md` reads `skill`. Frontmatter opens with a first
        line of `---` and closes at the next such line; a file without a closing line
        has none."""
        if skill.startswith("---\n"):
            rest = skill.removeprefix("---\n")
            end = 0
            # Only `\n` ends a line, as in the Rust reader.
            for line in rest.split("\n"):
                end += len(line) + 1
                if line == "---":
                    return cls(plugin, name, rest[end:])
        return cls(plugin, name, skill)

    @property
    def key(self) -> tuple[str, str]:
        return self.plugin, self.name

    def __str__(self) -> str:
        return (
            f'<convention name="{self.plugin}:{self.name}">\n'
            f"{self.text.strip()}\n</convention>\n"
        )


@dataclass(frozen=True, slots=True)
class Conventions:
    """The conventions of every selected plugin, ordered by plugin and then name, each
    named once.

    Its text is each convention in its tag, a blank line apart.
    """

    items: tuple[Convention, ...]

    def __post_init__(self) -> None:
        keys = [convention.key for convention in self.items]
        if keys != sorted(set(keys)):
            raise ValueError("Conventions must be ordered and named once each.")

    @classmethod
    def collect(cls, conventions: Iterable[Convention]) -> Conventions:
        items = sorted(conventions, key=lambda convention: convention.key)
        for first, second in pairwise(items):
            if first.key == second.key:
                raise ConventionsError(
                    f"Two selected plugins named {first.plugin} both have the "
                    f"convention {first.name}. Select only one of them."
                )
        return cls(tuple(items))

    def __bool__(self) -> bool:
        return bool(self.items)

    def __str__(self) -> str:
        return "\n".join(str(convention) for convention in self.items)

    def file(self, folder: Path) -> Path:
        """The file in `folder` holding this text, named by its digest.

        An existing file is reused only when it holds exactly this text; otherwise it
        is written again. A launch can hand the path to a client that starts in another
        process, so the file is never removed.
        """
        data = str(self).encode()
        path = folder / f"{hashlib.sha256(data).hexdigest()}.md"
        try:
            existing = path.read_bytes()
        except FileNotFoundError:
            existing = None
        except OSError as error:
            raise ConventionsError(f"Cannot read {path}: {error}") from error
        if existing == data:
            return path
        # Not boltons' `atomic_save`: its one `<name>.part` file would make launches
        # of one selection collide, and the Windows case below would still be TJ's.
        staged: Path | None = None
        try:
            folder.mkdir(parents=True, exist_ok=True)
            with tempfile.NamedTemporaryFile(dir=folder, delete=False) as stream:
                staged = Path(stream.name)
                stream.write(data)
                stream.flush()
                os.fsync(stream.fileno())
            try:
                staged.replace(path)
            except PermissionError:
                # Windows refuses to replace a file that is open, as one a concurrent
                # launch just wrote can be.
                if path.read_bytes() != data:
                    raise
        except OSError as error:
            raise ConventionsError(f"Cannot write {path}: {error}") from error
        finally:
            # Closing the tab raises too, and nothing else cleans the folder.
            if staged is not None:
                staged.unlink(missing_ok=True)
        return path
