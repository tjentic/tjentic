"""Create tracker items once through the installed listener."""

import re
import subprocess
import tomllib
from collections.abc import Mapping, Sequence
from pathlib import Path
from typing import NamedTuple

from tjentic.errors import TjenticError
from tjentic.watch.native import Watch

_PROPERTIES: dict[str, object] = {
    "title": {"type": "string", "minLength": 1},
    "description": {"type": "string", "description": "Plain text"},
    "request_id": {
        "type": "string",
        "format": "uuid",
        "description": "A UUID for a separate item with identical content. "
        "Reuse it on every retry of that item.",
    },
    "tracker": {
        "type": "string",
        "description": "The project's name for the destination, "
        "when it selects several",
    },
    "fields": {
        "type": "object",
        "additionalProperties": {"type": "string"},
        "description": "Values for fields the destination requires",
    },
    "parent": {
        "type": "string",
        "description": "The item to create this one under: "
        "an id, #id, URL or provider:scope:id",
    },
}

CREATE_TOOL = {
    "name": "create_item",
    "description": (
        "Create one tracker item when the user asks for a new issue or work item. "
        "It goes to the GitHub repository or Azure Boards project that this "
        "project selects in .tjentic/tracker.toml. Repeating the same request "
        "returns its recorded result. If a write was interrupted, the tool "
        "reports how to check its outcome before retrying."
    ),
    "inputSchema": {
        "type": "object",
        "properties": _PROPERTIES,
        "required": ["title"],
        "additionalProperties": False,
    },
}


def _text(request: Mapping[str, object], name: str) -> str | None:
    value = request.get(name)
    if value is not None and not isinstance(value, str):
        raise TjenticError(f"Expected text for {name}.")
    return value


def create_arguments(
    directory: Path, request: Mapping[str, object]
) -> tuple[list[str], str]:
    """The listener's create arguments for a tool request, and its description.

    Values use the `--name=value` form so text starting with `-` stays a value.
    """
    unknown = set(request) - set(_PROPERTIES)
    if unknown:
        raise TjenticError(f"Unknown item properties: {', '.join(sorted(unknown))}.")
    title = _text(request, "title")
    if title is None:
        raise TjenticError("An item needs a title.")
    arguments = [
        "create",
        f"--directory={directory}",
        f"--title={title}",
        "--description-file=-",
    ]
    for name in ("tracker", "parent", "request_id"):
        value = _text(request, name)
        if value is not None:
            arguments.append(f"--{name.replace('_', '-')}={value}")
    fields = request.get("fields", {})
    if not isinstance(fields, Mapping):
        raise TjenticError("Expected fields as names and text values.")
    for name, value in fields.items():
        if not isinstance(name, str) or not isinstance(value, str):
            raise TjenticError("Expected fields as names and text values.")
        if "=" in name:
            # The listener splits NAME=VALUE at the first `=`.
            raise TjenticError(f"{name!r} is not a field name.")
        arguments.append(f"--field={name}={value}")
    return arguments, _text(request, "description") or ""


def create(watch: Watch, directory: Path, request: Mapping[str, object]) -> str:
    """Create the requested item, returning the listener's JSON account of it."""
    arguments, description = create_arguments(directory, request)
    result = subprocess.run(
        [
            watch.listener,
            "--state",
            watch.state,
            "items",
            f"--config={watch.config}",
            *arguments,
        ],
        # A pipe, never the caller's stdin: the tool server reads its requests there.
        # Bytes, so Windows does not turn the description's newlines into CRLF.
        input=description.encode("utf-8"),
        capture_output=True,
        check=False,
    )
    if result.returncode:
        message = result.stderr.decode("utf-8", errors="replace").strip()
        raise TjenticError(message or "TJ listener exited.")
    return result.stdout.decode("utf-8").strip()


class Repository(NamedTuple):
    """A GitHub repository, in lower case because GitHub ignores case in names."""

    owner: str
    name: str


class Reference(NamedTuple):
    """One GitHub issue or pull request, which share a number sequence."""

    repository: Repository
    number: int


_REFERENCE = re.compile(
    r"""
    https?://github\.com/(?P<url_owner>[\w.-]+)/(?P<url_name>[\w.-]+)
        /(?:issues|pull)/(?P<url_number>\d+)\b
    |
    (?<![\w/.-])(?:(?P<owner>[\w.-]+)/)?(?P<name>[\w.-]+)?\#(?P<number>\d+)\b
    """,
    re.VERBOSE,
)


def github_repositories(root: Path) -> tuple[Repository, ...]:
    """The GitHub repositories a worktree's `.tjentic/tracker.toml` selects."""
    file = root / ".tjentic" / "tracker.toml"
    try:
        document = tomllib.loads(file.read_text(encoding="utf-8"))
    except FileNotFoundError:
        return ()
    except (OSError, tomllib.TOMLDecodeError) as error:
        raise TjenticError(f"Cannot read {file}: {error}") from error
    selected = []
    for entry in document.get("trackers", {}).values():
        if entry.get("provider") == "github":
            owner, _, name = str(entry.get("repository", "")).partition("/")
            if owner and name:
                selected.append(Repository(owner.lower(), name.lower()))
    return tuple(selected)


def references(text: str, repositories: Sequence[Repository]) -> set[Reference]:
    """Every GitHub issue or pull request that `text` names, in any spelling.

    A full URL and `OWNER/REPO#N` name their repository. `#N` and `REPO#N` name
    each of `repositories` that fits, so they refer to the project's own tracker.
    """
    found: set[Reference] = set()
    for match in _REFERENCE.finditer(text):
        if match["url_number"]:
            number = int(match["url_number"])
            named = [Repository(match["url_owner"].lower(), match["url_name"].lower())]
        else:
            number = int(match["number"])
            if match["owner"] and match["name"]:
                named = [Repository(match["owner"].lower(), match["name"].lower())]
            else:
                # A bare `#N`, or a `REPO#N` that no selected repository fits, may
                # still be a spelling of the project's own issue, so it is not skipped.
                short = (match["name"] or "").lower()
                named = [
                    repository
                    for repository in repositories
                    if repository.name == short
                ] or list(repositories)
        found.update(Reference(repository, number) for repository in named)
    return found


def named_references(name: str, repositories: Sequence[Repository]) -> set[Reference]:
    """The references that `name` is, empty when it is any other text."""
    if _REFERENCE.fullmatch(name.strip()) is None:
        return set()
    return references(name, repositories)
