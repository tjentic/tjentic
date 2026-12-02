"""`tj review`: review a pull request's exact head and set its `review` status."""

from __future__ import annotations

import argparse
import shutil
from collections.abc import Callable, Mapping
from contextlib import suppress
from dataclasses import dataclass
from pathlib import Path
from typing import Protocol
from uuid import uuid4

from tjentic import standards
from tjentic.errors import TjenticError
from tjentic.hosts.host import Host
from tjentic.plugins.startup import Installation
from tjentic.review import checkout, claude, codex, github, process, report, selection
from tjentic.review.checkout import Candidate
from tjentic.review.findings import Findings, ReviewIncompleteError, State, prompt
from tjentic.sessions.launch import ModelSettings
from tjentic.workflows.lanes import Lane, lane_settings

type Verified = Callable[[Host, Path, Mapping[str, str]], Mapping[str, Installation]]

PASS_DEADLINE_SECONDS = 30 * 60
# A review is ordinary review, and the reviewed agent never picks its reviewer's model.
LANE = Lane.L4


class Reviewer(Protocol):
    HOST: Host

    def model(
        self, settings: ModelSettings, environment: Mapping[str, str]
    ) -> ModelSettings: ...

    def native(
        self,
        worktree: Path,
        candidate: Candidate,
        folder: Path,
        settings: ModelSettings,
        environment: Mapping[str, str],
        timeout: float,
    ) -> str: ...

    def judge(
        self,
        worktree: Path,
        prompt: str,
        folder: Path,
        settings: ModelSettings,
        environment: Mapping[str, str],
        timeout: float,
    ) -> object: ...


_NATIVE: tuple[Reviewer, ...] = (claude, codex)
_REVIEWERS = {reviewer.HOST: reviewer for reviewer in _NATIVE}


def add_command(commands: argparse._SubParsersAction[argparse.ArgumentParser]) -> None:
    review = commands.add_parser(
        "review",
        help="review a pull request's head and set its review status",
        description=(
            "Review the whole pull request, from its merge base to its head, in a new "
            "detached checkout, post the findings as a comment and set the head's "
            "review status. Run it from a clone of the pull request's repository."
        ),
    )
    review.add_argument(
        "pull_request", metavar="PR", help="a number, #N, OWNER/REPO#N or URL"
    )
    review.add_argument(
        "--host",
        type=Host,
        choices=list(Host),
        help="the client to review with (required outside a session)",
    )


@dataclass(frozen=True, slots=True)
class _Target:
    """One review's pull request, its candidate and the checkout of its head."""

    pull: github.PullRequest
    candidate: Candidate
    worktree: Path
    environment: Mapping[str, str]

    def comment(self, body: str) -> str:
        return github.comment(self.pull, body, self.worktree, self.environment)

    def status(self, state: State, description: str, target: str) -> None:
        github.set_status(
            self.pull,
            self.candidate.head,
            state,
            description,
            target,
            self.worktree,
            self.environment,
        )


def run(
    args: argparse.Namespace,
    directory: Path,
    environment: Mapping[str, str],
    *,
    lanes: Path,
    cache: Path,
    timeout: float = PASS_DEADLINE_SECONDS,
    verified: Verified = standards.verified,
) -> int:
    """Review, comment and set the status. Returns the exit code of the status set.

    `verified` gives the checked plugin installs a session at the head loads.
    """
    host = args.host or Host.current(environment)
    if host is None:
        raise TjenticError(
            "Outside a host session, pass --host codex or --host claude."
        )
    reviewer = _REVIEWERS[host]
    pull = github.read(args.pull_request, directory, environment)
    clone = checkout.clone_root(directory, environment)
    own = github.repository_of(clone, environment)
    if own.lower() != pull.repository.lower():
        raise TjenticError(
            f"Run tj review from a clone of {pull.repository}; {clone} is a clone "
            f"of {own}."
        )
    candidate = checkout.fetch(
        clone, pull.clone_url, pull.number, pull.base_head, pull.head, environment
    )
    folder = cache / "tjentic" / "reviews" / uuid4().hex
    try:
        with checkout.checkout(
            clone, candidate, folder / "checkout", environment
        ) as worktree:
            paths = checkout.changed_paths(worktree, candidate, environment)
            choice = selection.Choice.read(
                checkout.read_at(
                    worktree, pull.base_head, selection.CONFIG, environment
                )
            )
            applied = selection.at_head(
                verified(host, worktree, environment),
                choice,
                documentation_only=bool(paths)
                and all(path.endswith(".md") for path in paths),
            )
            child = process.environment(environment, folder / "state")
            settings = reviewer.model(lane_settings(lanes, host)[LANE], child)
            target = _Target(pull, candidate, worktree, environment)
            return _review(
                target,
                reviewer,
                report.Reviewer(host.provider, LANE, settings.model, settings.effort),
                applied,
                _Pass(folder, settings, child, timeout),
            )
    finally:
        # Best effort, like the checkout's removal: the result is already posted.
        shutil.rmtree(folder, ignore_errors=True)


@dataclass(frozen=True, slots=True)
class _Pass:
    """How each pass runs: its scratch folder, lane, environment and deadline."""

    folder: Path
    settings: ModelSettings
    environment: Mapping[str, str]
    timeout: float


def _review(
    target: _Target,
    reviewer: Reviewer,
    who: report.Reviewer,
    applied: selection.Standards,
    passes: _Pass,
) -> int:
    """Set `pending`, review, and replace it with the result.

    Whatever stops the review after `pending`, the head doesn't keep it: TJ tries to
    set `error` before the failure goes on.
    """
    target.status(
        State.PENDING, report.reviewing(target.candidate, who), target.pull.url
    )
    try:
        return _conclude(target, reviewer, who, applied, passes)
    except BaseException as error:
        with suppress(TjenticError):
            target.status(State.ERROR, report.failed(str(error)), target.pull.url)
        raise


def _conclude(
    target: _Target,
    reviewer: Reviewer,
    who: report.Reviewer,
    applied: selection.Standards,
    passes: _Pass,
) -> int:
    candidate, worktree = target.candidate, target.worktree
    try:
        native = reviewer.native(
            worktree,
            candidate,
            passes.folder,
            passes.settings,
            passes.environment,
            passes.timeout,
        )
        checkout.require_unchanged(worktree, candidate, target.environment)
        procedure = applied.procedure
        result = reviewer.judge(
            worktree,
            prompt(
                candidate.range,
                native,
                applied.conventions,
                (procedure.name, procedure.text) if procedure else None,
            ),
            passes.folder,
            passes.settings,
            passes.environment,
            passes.timeout,
        )
        checkout.require_unchanged(worktree, candidate, target.environment)
        findings = Findings.parse(result)
    except ReviewIncompleteError as error:
        url = target.comment(report.incomplete(candidate, who, str(error)))
        target.status(State.ERROR, report.failed(str(error)), url)
        print(f"The review of {candidate.short_range} did not finish: {error}")
        print(url)
        return State.ERROR.exit_code
    url = target.comment(report.body(candidate, who, applied, findings, native))
    description = report.verdict(candidate, findings)
    target.status(findings.state, description, url)
    print(description)
    print(url)
    return findings.state.exit_code
