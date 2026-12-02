"""The comment TJ posts for a review, and its status's description."""

from __future__ import annotations

from collections.abc import Iterable
from dataclasses import dataclass

from tjentic.review.checkout import Candidate
from tjentic.review.findings import Finding, Findings, Kind
from tjentic.review.selection import Standards

# GitHub's limit for a commit status's description.
_DESCRIPTION_LIMIT = 140
# The built-in output the comment keeps, well inside GitHub's 65,536-character limit
# for a comment.
_NATIVE_LIMIT = 40_000


@dataclass(frozen=True, slots=True)
class Reviewer:
    """Who reviewed: the client, and the lane's model and effort."""

    client: str
    model: str
    effort: str


def _header(candidate: Candidate, reviewer: Reviewer) -> list[str]:
    return [
        f"## TJ review of `{candidate.head}`",
        "",
        f"Range `{candidate.range}`: the whole pull request, from its merge base "
        "with the base branch to this head.",
        f"Reviewer: {reviewer.client}, `{reviewer.model}` at `{reviewer.effort}` "
        "(lane L4).",
    ]


def _count(number: int, noun: str) -> str:
    return f"{number} {noun}" if number == 1 else f"{number} {noun}s"


def _cell(text: str) -> str:
    """Reviewer text as one table cell: one line, its pipes and backticks escaped."""
    return " ".join(text.split()).replace("|", "\\|").replace("`", "\\`")


def _table(findings: Iterable[Finding]) -> list[str]:
    rows = [
        "| Where | Kind | Severity | Convention | Finding |",
        "| --- | --- | --- | --- | --- |",
    ]
    for finding in findings:
        text = _cell(f"{finding.summary} {finding.consequence}")
        rows.append(
            f"| {_cell(finding.location)} | {finding.kind} | {finding.severity} "
            f"| {_cell(finding.convention or '')} | {text} |"
        )
    return rows


def _details(summary: str, text: str) -> list[str]:
    text = text.strip()
    if len(text) > _NATIVE_LIMIT:
        text = (
            text[:_NATIVE_LIMIT] + "\n[TJ cut the rest: it is too long for a comment.]"
        )
    return [
        "",
        f"<details><summary>{summary}</summary>",
        "",
        "````text",
        text.replace("````", "` ` ` `"),
        "````",
        "",
        "</details>",
    ]


def body(
    candidate: Candidate,
    reviewer: Reviewer,
    standards: Standards,
    findings: Findings,
    native: str,
) -> str:
    lines = _header(candidate, reviewer)
    procedure = standards.procedure.name if standards.procedure else "TJ's default"
    lines.append(f"Procedure: {procedure}.")
    plugins = ", ".join(
        f"`{plugin.identity}` at `{plugin.revision[:12]}`"
        for plugin in standards.plugins
    )
    lines.append(f"Conventions: {plugins or 'none selected'}.")
    lines.append("")
    blocking = findings.blocking
    if blocking:
        lines.append(f"**{_count(len(blocking), 'blocking finding')}.**")
        lines += ["", *_table(blocking)]
    else:
        lines.append("**No blocking findings.**")
    others = [finding for finding in findings.findings if not finding.kind.blocks]
    if others:
        lines += ["", f"{len(others)} not blocking:", "", *_table(others)]
    if findings.dismissed:
        lines += ["", "Built-in findings the second pass dropped:", ""]
        lines += [f"- {item.native}: {item.reason}" for item in findings.dismissed]
    if findings.gaps:
        lines += ["", "Not checked:", ""]
        lines += [f"- {gap}" for gap in findings.gaps]
    lines += _details("The built-in reviewer's output", native)
    return "\n".join(lines) + "\n"


def incomplete(candidate: Candidate, reviewer: Reviewer, reason: str) -> str:
    lines = _header(candidate, reviewer)
    lines += [
        "",
        f"**The review did not finish:** {reason}",
        "",
        "The `review` status is `error`, which blocks the merge. Run `tj review` "
        "again.",
    ]
    return "\n".join(lines) + "\n"


def _fit(text: str) -> str:
    if len(text) <= _DESCRIPTION_LIMIT:
        return text
    return text[: _DESCRIPTION_LIMIT - 1] + "…"


def reviewing(candidate: Candidate, reviewer: Reviewer) -> str:
    return _fit(f"TJ is reviewing {candidate.short_range} with {reviewer.client}")


def verdict(candidate: Candidate, findings: Findings) -> str:
    blocking = findings.blocking
    if not blocking:
        return _fit(f"No blocking findings in {candidate.short_range}")
    defects = sum(finding.kind is Kind.DEFECT for finding in blocking)
    rules = len(blocking) - defects
    return _fit(
        f"{_count(len(blocking), 'blocking finding')} in {candidate.short_range}: "
        f"{_count(defects, 'defect')}, {_count(rules, 'standards finding')}"
    )


def failed(reason: str) -> str:
    return _fit(f"Review did not finish: {reason}")
