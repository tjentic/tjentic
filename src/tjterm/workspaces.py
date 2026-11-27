import os
import subprocess
from dataclasses import dataclass
from pathlib import Path
from typing import Self

from tjterm.errors import TjtermError


@dataclass(frozen=True)
class Workspace:
    directory: Path
    worktrees: frozenset[Path]

    @classmethod
    def discover(cls, directory: Path) -> Self:
        try:
            result = subprocess.run(
                ["git", "-C", str(directory), "worktree", "list", "--porcelain", "-z"],
                capture_output=True,
                check=False,
                timeout=10,
            )
        except FileNotFoundError:
            return cls(directory.resolve(), frozenset())
        except (OSError, subprocess.TimeoutExpired) as error:
            raise TjtermError(f"Could not discover Git worktrees: {error}") from error
        if result.returncode:
            # A regular directory can own its own Codex sessions too.
            if any(
                (path / ".git").exists() for path in (directory, *directory.parents)
            ):
                raise TjtermError("Git could not list this project's worktrees.")
            return cls(directory.resolve(), frozenset())
        roots = frozenset(
            Path(os.fsdecode(field.removeprefix(b"worktree "))).resolve()
            for field in result.stdout.split(b"\0")
            if field.startswith(b"worktree ")
        )
        return cls(directory.resolve(), roots)

    def contains(self, directory: Path) -> bool:
        directory = directory.resolve()
        if not self.worktrees:
            return directory == self.directory
        for path in (directory, *directory.parents):
            if path in self.worktrees:
                return True
            if (path / ".git").exists():
                return False
        return False
