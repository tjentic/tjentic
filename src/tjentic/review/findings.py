"""What a review reports: TJ's schema for the findings, their rating and the verdict."""

from __future__ import annotations

from collections.abc import Mapping
from dataclasses import dataclass
from enum import StrEnum
from typing import Self

from tjentic.errors import TjenticError


class ReviewIncompleteError(TjenticError):
    """A reviewer pass crashed, timed out, moved the checkout or returned no verdict."""


class State(StrEnum):
    """A `review` commit status, and the exit code `tj review` gives it."""

    PENDING = ("pending", 2)
    SUCCESS = ("success", 0)
    FAILURE = ("failure", 1)
    ERROR = ("error", 2)

    exit_code: int

    def __new__(cls, value: str, *data: int) -> Self:
        member = str.__new__(cls, value)
        member._value_ = value
        (member.exit_code,) = data
        return member


class Kind(StrEnum):
    """What a finding is. A defect or a standards violation blocks the merge."""

    DEFECT = ("defect", True)
    STANDARDS = ("standards", True)
    PREFERENCE = ("preference", False)

    blocks: bool

    def __new__(cls, value: str, *data: bool) -> Self:
        member = str.__new__(cls, value)
        member._value_ = value
        (member.blocks,) = data
        return member


class Severity(StrEnum):
    CRITICAL = "CRITICAL"
    HIGH = "HIGH"
    MEDIUM = "MEDIUM"
    LOW = "LOW"


_FINDING = {
    "file": {"type": "string"},
    "line": {"type": ["integer", "null"]},
    "kind": {"type": "string", "enum": [kind.value for kind in Kind]},
    "severity": {"type": "string", "enum": [severity.value for severity in Severity]},
    "convention": {"type": ["string", "null"]},
    "summary": {"type": "string"},
    "consequence": {"type": "string"},
    "native": {"type": ["integer", "null"]},
}
_DISMISSAL = {"native": {"type": "integer"}, "reason": {"type": "string"}}


def _strict(properties: Mapping[str, object]) -> dict[str, object]:
    # Codex's structured output needs every property listed as required.
    return {
        "type": "object",
        "additionalProperties": False,
        "required": list(properties),
        "properties": dict(properties),
    }


_RESULT = {
    "findings": {"type": "array", "items": _strict(_FINDING)},
    "dismissed": {"type": "array", "items": _strict(_DISMISSAL)},
    "gaps": {"type": "array", "items": {"type": "string"}},
}
SCHEMA = _strict(_RESULT)


def _fields(value: object, names: Mapping[str, object], what: str) -> dict[str, object]:
    if not isinstance(value, dict) or set(value) != set(names):
        raise ReviewIncompleteError(f"The reviewer returned an unreadable {what}.")
    return value


def _text(value: object, what: str) -> str:
    if not isinstance(value, str):
        raise ReviewIncompleteError(f"The reviewer returned an unreadable {what}.")
    return value


def _number(value: object, what: str) -> int | None:
    if value is None:
        return None
    if isinstance(value, bool) or not isinstance(value, int):
        raise ReviewIncompleteError(f"The reviewer returned an unreadable {what}.")
    return value


def _rows(value: object, what: str) -> list[object]:
    if not isinstance(value, list):
        raise ReviewIncompleteError(f"The reviewer returned an unreadable {what}.")
    return value


@dataclass(frozen=True, slots=True)
class Finding:
    file: str
    line: int | None
    kind: Kind
    severity: Severity
    convention: str | None
    summary: str
    consequence: str
    native: int | None

    @classmethod
    def parse(cls, value: object) -> Self:
        row = _fields(value, _FINDING, "finding")
        convention = row["convention"]
        try:
            kind = Kind(_text(row["kind"], "finding"))
            severity = Severity(_text(row["severity"], "finding"))
        except ValueError as error:
            raise ReviewIncompleteError(
                "The reviewer returned an unknown rating."
            ) from error
        return cls(
            _text(row["file"], "finding"),
            _number(row["line"], "finding"),
            kind,
            severity,
            None if convention is None else _text(convention, "finding"),
            _text(row["summary"], "finding"),
            _text(row["consequence"], "finding"),
            _number(row["native"], "finding"),
        )

    @property
    def location(self) -> str:
        return self.file if self.line is None else f"{self.file}:{self.line}"


@dataclass(frozen=True, slots=True)
class Dismissal:
    """A finding of the built-in reviewer that the second pass dropped, and why."""

    native: int
    reason: str

    @classmethod
    def parse(cls, value: object) -> Self:
        row = _fields(value, _DISMISSAL, "dismissal")
        native = _number(row["native"], "dismissal")
        if native is None:
            raise ReviewIncompleteError(
                "The reviewer returned an unreadable dismissal."
            )
        return cls(native, _text(row["reason"], "dismissal"))


@dataclass(frozen=True, slots=True)
class Findings:
    findings: tuple[Finding, ...]
    dismissed: tuple[Dismissal, ...]
    gaps: tuple[str, ...]

    @classmethod
    def parse(cls, value: object) -> Self:
        """Read the second pass's output, refusing anything outside `SCHEMA`."""
        row = _fields(value, _RESULT, "result")
        return cls(
            tuple(Finding.parse(item) for item in _rows(row["findings"], "result")),
            tuple(Dismissal.parse(item) for item in _rows(row["dismissed"], "result")),
            tuple(_text(gap, "gap") for gap in _rows(row["gaps"], "result")),
        )

    @property
    def blocking(self) -> tuple[Finding, ...]:
        return tuple(finding for finding in self.findings if finding.kind.blocks)

    @property
    def state(self) -> State:
        return State.FAILURE if self.blocking else State.SUCCESS


def prompt(
    commits: str, native: str, conventions: str, procedure: tuple[str, str] | None
) -> str:
    """The second pass's instructions. `procedure` is a task skill's name and text."""
    parts = [
        f"TJ is reviewing the whole change {commits} in this checkout, which is "
        "detached at the head. Keep the review read-only.",
        "TJ has already run the client's built-in reviewer on that range and resolved "
        "the conventions the repository selects. Don't run either again. The built-in "
        "reviewer's output follows, and its findings count from 0 in the order given.",
        f"<native-review>\n{native.strip()}\n</native-review>",
    ]
    if conventions:
        parts.append(f"The repository selects these conventions.\n\n{conventions}")
    if procedure:
        name, text = procedure
        parts.append(
            f"Follow the repository's review procedure, {name}, for everything "
            "except running the built-in reviewer and resolving conventions, which "
            f'TJ did.\n\n<procedure name="{name}">\n{text}\n</procedure>'
        )
    parts.append(
        "Verify each built-in finding against the code, and apply each convention "
        "to the changed behaviour. Return every finding that remains. Give each a "
        'kind: "defect" for a correctness, security or data defect, "standards" '
        'for a convention the change breaks, naming it, and "preference" for '
        "anything else. Rate its severity CRITICAL, HIGH, MEDIUM or LOW. Set "
        '"native" to the built-in finding it keeps, or null. List each built-in '
        'finding you drop in "dismissed", with the reason, and anything you could '
        'not check in "gaps".'
    )
    return "\n\n".join(parts)
