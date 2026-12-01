"""Keep a Git command on the repository of the directory it runs in."""

from collections.abc import Mapping

_LOCATIONS = ("GIT_DIR", "GIT_WORK_TREE", "GIT_COMMON_DIR")


def without_git_location(environment: Mapping[str, str]) -> dict[str, str]:
    """Drop the variables a Git hook or alias sets to name its own repository."""
    return {
        name: value for name, value in environment.items() if name not in _LOCATIONS
    }
