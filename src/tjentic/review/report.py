"""The comment TJ posts for a review, and its status's description."""

from __future__ import annotations

import re
from collections.abc import Iterable
from dataclasses import dataclass

from tjentic.review.checkout import Candidate
from tjentic.review.findings import Finding, Findings, Kind
from tjentic.review.selection import Standards
from tjentic.workflows.lanes import Lane

# GitHub's limit for a commit status's description.
_DESCRIPTION_LIMIT = 140
# GitHub refuses a comment over 65,536 characters; the built-in output gets what's left.
_COMMENT_LIMIT = 60_000
# The most of one finding, reason or gap the comment shows.
_ITEM_LIMIT = 2_000
_CUT = "[TJ cut the rest: it is too long for a comment.]"
# What the built-in output keeps however long the findings are.
_NATIVE_ROOM = 5_000


@dataclass(frozen=True, slots=True)
class Reviewer:
    """Who reviewed: the client, the lane, and its model and effort."""

    client: str
    lane: Lane
    model: str
    effort: str


def _header(candidate: Candidate, reviewer: Reviewer) -> list[str]:
    return [
        f"## TJ review of `{candidate.head}`",
        "",
        f"Range `{candidate.range}`: the whole pull request, from its merge base "
        "with the base branch to this head.",
        f"Reviewer: {reviewer.client}, `{reviewer.model}` at `{reviewer.effort}` "
        f"(lane {reviewer.lane}).",
    ]


def _count(number: int, noun: str) -> str:
    return f"{number} {noun}" if number == 1 else f"{number} {noun}s"


def _inline(text: str) -> str:
    """Reviewer text as one inert line: no mention, image, link, HTML or line break.

    The pull request can steer what the reviewer writes, and the comment is posted as
    you. An `@` and a link get a word joiner, and an image or HTML tag is escaped,
    since a reader's browser would fetch its URL and carry whatever it holds.
    """
    line = " ".join(text.split())
    if len(line) > _ITEM_LIMIT:
        line = f"{line[:_ITEM_LIMIT]} {_CUT}"
    return (
        line.replace("\\", "\\\\")
        .replace("&", "&amp;")
        .replace("<", "&lt;")
        .replace("![", "!\\[")
        .replace("](", "]\u2060(")
        .replace("@", "@\u2060")
    )


def _cell(text: str) -> str:
    return _inline(text).replace("|", "\\|")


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


def _details(summary: str, text: str, limit: int) -> list[str]:
    # A long run of backticks becomes a note, so the fence below stays short.
    text = re.sub("`{10,}", lambda run: f"[{len(run.group())} backticks]", text.strip())
    if len(text) > limit:
        text = f"{text[: max(limit, 0)]}\n{_CUT}"
    # A fence longer than any run of backticks in the text, so the text can't close it.
    longest = max((len(run) for run in re.findall("`+", text)), default=0)
    fence = "`" * max(3, longest + 1)
    return [
        "",
        f"<details><summary>{summary}</summary>",
        "",
        f"{fence}text",
        text,
        fence,
        "",
        "</details>",
    ]


def _within(lines: list[str], limit: int) -> list[str]:
    """The lines that fit in `limit` characters, and a note of how many didn't."""
    kept: list[str] = []
    used = len(_CUT) + 40
    for index, line in enumerate(lines):
        used += len(line) + 1
        if used > limit:
            return [*kept, "", f"{_CUT} {len(lines) - index} more lines."]
        kept.append(line)
    return kept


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
        lines += [
            f"- {item.native}: {_inline(item.reason)}" for item in findings.dismissed
        ]
    if findings.gaps:
        lines += ["", "Not checked:", ""]
        lines += [f"- {_inline(gap)}" for gap in findings.gaps]
    lines = _within(lines, _COMMENT_LIMIT - _NATIVE_ROOM)
    room = _COMMENT_LIMIT - sum(len(line) + 1 for line in lines)
    lines += _details("The built-in reviewer's output", native, room)
    return "\n".join(lines) + "\n"


def incomplete(candidate: Candidate, reviewer: Reviewer, reason: str) -> str:
    lines = _header(candidate, reviewer)
    lines += [
        "",
        f"**The review did not finish:** {_inline(reason)}",
        "",
        "The `review` status is `error`, which blocks the merge. Run `tj review` "
        "again.",
    ]
    return "\n".join(lines) + "\n"


def _fit(text: str) -> str:
    text = " ".join(text.split())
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
