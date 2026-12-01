"""Keep a Git command on the repository of the directory it runs in."""

from collections.abc import Mapping, MutableMapping

# `git rev-parse --local-env-vars`, without the configuration a person may set.
_LOCATIONS = (
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_DIR",
    "GIT_GRAFT_FILE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_OBJECT_DIRECTORY",
    "GIT_PREFIX",
    "GIT_REPLACE_REF_BASE",
    "GIT_SHALLOW_FILE",
    "GIT_WORK_TREE",
)


def without_git_location(environment: Mapping[str, str]) -> dict[str, str]:
    """Drop the variables a Git hook or alias sets to name its own repository."""
    return {
        name: value for name, value in environment.items() if name not in _LOCATIONS
    }


def forget_git_location(environment: MutableMapping[str, str]) -> None:
    """Drop them from this process, so no command or client it starts inherits them."""
    for name in _LOCATIONS:
        environment.pop(name, None)
