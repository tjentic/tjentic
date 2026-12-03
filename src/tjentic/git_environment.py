"""Keep a Git command on the repository of the directory it runs in."""

from collections.abc import Mapping, MutableMapping

# What a hook or alias sets to point Git at its repository, index or work tree.
_REDIRECTS = (
    "GIT_COMMON_DIR",
    "GIT_DIR",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_PREFIX",
    "GIT_WORK_TREE",
)
# The rest of `git rev-parse --local-env-vars`, apart from configuration. A person may
# set these for a session, but they must not change what TJ reads about a directory.
_ADJUSTMENTS = (
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_GRAFT_FILE",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_REPLACE_REF_BASE",
    "GIT_SHALLOW_FILE",
)


def without_git_location(environment: Mapping[str, str]) -> dict[str, str]:
    """The environment for TJ's own question about the repository in a directory."""
    local = {*_REDIRECTS, *_ADJUSTMENTS}
    return {name: value for name, value in environment.items() if name not in local}


def forget_git_location(environment: MutableMapping[str, str]) -> None:
    """Keep every command and client this process starts on its own directory."""
    for name in _REDIRECTS:
        environment.pop(name, None)
