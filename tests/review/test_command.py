import argparse
from collections.abc import Mapping
from pathlib import Path

import pytest
from fake_forge import FINDINGS, Forge, git, posix

from tjentic.errors import TjenticError
from tjentic.hosts.host import Host
from tjentic.plugins.startup import Installation
from tjentic.review.command import run
from tjentic.review.findings import State

pytestmark = posix

DEFECT = {
    "file": "app.py",
    "line": 1,
    "kind": "defect",
    "severity": "HIGH",
    "convention": None,
    "summary": "x is wrong.",
    "consequence": "Every caller gets 2.",
    "native": 0,
}
PREFERENCE = {**DEFECT, "kind": "preference", "severity": "LOW"}
CODEX_LANES = "".join(
    f'[codex.L{n}]\ntier = "terra"\neffort = "high"\n' for n in range(1, 7)
)


def _strings(call: Mapping[str, object], key: str) -> list[str]:
    values = call[key]
    assert isinstance(values, list)
    return [str(value) for value in values]


def review(
    forge: Forge,
    host: Host | None = Host.CLAUDE,
    *,
    reference: str = "7",
    timeout: float = 60,
    installs: Mapping[str, Installation] | None = None,
) -> int:
    lanes = forge.root / "lanes.toml"
    lanes.write_text(CODEX_LANES, encoding="utf-8")

    def verified(
        host: Host, directory: Path, environment: Mapping[str, str]
    ) -> Mapping[str, Installation]:
        return installs or {}

    return run(
        argparse.Namespace(pull_request=reference, host=host),
        forge.other,
        forge.environment,
        lanes=lanes,
        cache=forge.root / "cache",
        timeout=timeout,
        verified=verified,
    )


def test_review_runs_in_a_new_checkout_of_the_head_from_another_worktree(
    forge: Forge,
) -> None:
    assert review(forge) == 0

    calls = forge.calls()
    assert [call["step"] for call in calls] == ["native", "judge"]
    merge_base = git(forge.clone, "merge-base", forge.base, forge.head)
    for call in calls:
        assert call["cwd"] != str(forge.other)
        assert call["head"] == forge.head
        assert "feature.py" in _strings(call, "files")
        assert "unrelated.py" not in _strings(call, "files")
        assert not Path(str(call["cwd"])).exists()
    assert f"{merge_base}..{forge.head}" in _strings(calls[0], "args")[1]
    assert list((forge.root / "cache" / "tjentic" / "reviews").iterdir()) == []
    assert "elsewhere" in git(forge.clone, "branch")
    assert git(forge.clone, "worktree", "list").count("\n") == 1


def test_review_sets_pending_then_success_on_the_exact_head(forge: Forge) -> None:
    assert review(forge) == 0

    statuses = forge.statuses()
    assert [status["state"] for status in statuses] == ["pending", "success"]
    assert {status["commit"] for status in statuses} == {forge.head}
    assert {status["context"] for status in statuses} == {"review"}
    assert statuses[1]["target_url"].endswith("#comment-2")
    [comment] = forge.comments()
    assert forge.head in comment
    assert f"..{forge.head}" in comment
    assert "No blocking findings" in comment


def test_review_after_a_push_sets_the_status_on_the_new_head_only(
    forge: Forge,
) -> None:
    first = forge.head
    assert review(forge) == 0
    second = forge.publish({"app.py": "x = 3\n"})
    forge.answer(findings={**FINDINGS, "findings": [DEFECT]})

    assert review(forge) == State.FAILURE.exit_code

    by_commit = {(status["commit"], status["state"]) for status in forge.statuses()}
    assert (first, "success") in by_commit
    assert (second, "failure") in by_commit
    assert (second, "success") not in by_commit


def test_review_without_standards_still_gets_a_native_review_and_a_status(
    forge: Forge,
) -> None:
    assert review(forge) == 0

    judge = forge.calls()[1]
    assert "<convention" not in str(judge["stdin"])
    assert "<procedure" not in str(judge["stdin"])
    assert "No issues found." in str(judge["stdin"])
    assert forge.statuses()[-1]["state"] == "success"


def _plugin(root: Path, files: dict[str, str]) -> Path:
    for name, text in files.items():
        path = root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
    return root


def test_review_applies_dev_and_python_and_the_named_procedure(forge: Forge) -> None:
    forge.configure('review = "dev:review"\n')
    dev = _plugin(
        forge.root / "dev",
        {
            "skills/conventions/review-findings/SKILL.md": "---\nname: x\n---\nRate.",
            "skills/tasks/review/SKILL.md": "---\nname: review\n---\nReview well.",
        },
    )
    python = _plugin(
        forge.root / "python",
        {"skills/conventions/testing/SKILL.md": "Use pytest."},
    )
    installs = {
        "dev@tjentic": Installation(dev, "a" * 40),
        "python@tjentic": Installation(python, "b" * 40),
    }

    assert review(forge, installs=installs) == 0

    prompt = str(forge.calls()[1]["stdin"])
    assert '<convention name="dev:review-findings">\nRate.\n</convention>' in prompt
    assert '<convention name="python:testing">\nUse pytest.\n</convention>' in prompt
    assert '<procedure name="dev:review">\nReview well.\n</procedure>' in prompt
    [comment] = forge.comments()
    assert f"`dev@tjentic` at `{'a' * 12}`" in comment
    assert f"`python@tjentic` at `{'b' * 12}`" in comment


def test_review_fails_on_a_defect_and_passes_a_lone_preference(forge: Forge) -> None:
    forge.answer(findings={**FINDINGS, "findings": [PREFERENCE]})
    assert review(forge) == 0
    forge.answer(findings={**FINDINGS, "findings": [{**DEFECT, "kind": "standards"}]})
    assert review(forge) == 1

    assert [status["state"] for status in forge.statuses()][1::2] == [
        "success",
        "failure",
    ]
    assert "1 blocking finding in" in forge.statuses()[-1]["description"]


@pytest.mark.parametrize(
    "scenario",
    [
        {"native": "crash"},
        {"judge": "crash"},
        {"native": "error"},
        {"judge": "write"},
        {"findings": {"findings": [], "gaps": []}},
        {"findings": {**FINDINGS, "findings": [{**DEFECT, "extra": 1}]}},
    ],
)
def test_review_fails_closed_with_an_error_status(
    forge: Forge, scenario: dict[str, object]
) -> None:
    forge.answer(**scenario)

    assert review(forge) == State.ERROR.exit_code

    assert [status["state"] for status in forge.statuses()] == ["pending", "error"]
    [comment] = forge.comments()
    assert "did not finish" in comment


def test_review_that_runs_past_its_deadline_is_an_error(forge: Forge) -> None:
    forge.answer(native="hang")

    assert review(forge, timeout=2) == State.ERROR.exit_code

    assert "did not finish within 2 seconds" in forge.statuses()[-1]["description"]


# asyncio uses a local socket pair to wake its event loop.
@pytest.mark.allow_hosts(["127.0.0.1"])
def test_review_with_codex_uses_the_lane_s_newest_release(forge: Forge) -> None:
    assert review(forge, Host.CODEX) == 0

    native, judge = forge.calls()
    for call in (native, judge):
        args = _strings(call, "args")
        assert args[args.index("-m") + 1] == "gpt-5.6-terra"
        assert "--ignore-user-config" in args
    args = _strings(native, "args")
    merge_base = git(forge.clone, "merge-base", forge.base, forge.head)
    assert args[args.index("--base") + 1] == merge_base


def test_review_keeps_the_reviewer_away_from_tj_state_and_the_session(
    forge: Forge,
) -> None:
    forge.environment["CLAUDE_CODE_SESSION_ID"] = "a-session"

    assert review(forge) == 0

    for call in forge.calls():
        assert call["session"] is None
        assert str(call["state"]).startswith(str(forge.root / "cache"))


def test_review_needs_a_client_outside_a_session(forge: Forge) -> None:
    with pytest.raises(TjenticError, match="pass --host"):
        review(forge, None)


def test_review_refuses_a_clone_of_another_repository(forge: Forge) -> None:
    forge.clone_of("tjentic/other")

    with pytest.raises(TjenticError, match="from a clone of tjentic/demo"):
        review(forge)

    assert forge.posts() == []
    assert forge.calls() == []


def test_review_refuses_a_head_that_moved_before_any_status(forge: Forge) -> None:
    work = forge.root / "author"
    git(work, "checkout", "--quiet", "feature")
    (work / "app.py").write_text("x = 9\n", encoding="utf-8")
    git(work, "commit", "--quiet", "-am", "Moved")
    git(work, "push", "--quiet", "--force", str(forge.bare), "feature:refs/pull/7/head")

    with pytest.raises(TjenticError, match="moved while TJ fetched it"):
        review(forge)

    assert forge.posts() == []


def test_review_that_cannot_comment_still_replaces_pending(forge: Forge) -> None:
    forge.refuse_comments()

    with pytest.raises(TjenticError, match="422"):
        review(forge)

    assert [status["state"] for status in forge.statuses()] == ["pending", "error"]


def test_review_of_a_rename_out_of_code_is_not_documentation_only(
    forge: Forge,
) -> None:
    forge.configure(
        'review = "dev:review"\nreview-documents = "documentation:review"\n'
    )
    work = forge.root / "author"
    git(work, "checkout", "--quiet", "feature")
    git(work, "rm", "--quiet", "app.py", "feature.py")
    (work / "app.md").write_text("x = 2\n", encoding="utf-8")
    git(work, "add", "app.md")
    git(work, "commit", "--quiet", "-m", "Rename")
    forge.publish({"notes.md": "notes\n"})
    dev = _plugin(
        forge.root / "dev",
        {"skills/tasks/review/SKILL.md": "Code review."},
    )
    documentation = _plugin(
        forge.root / "documentation",
        {"skills/tasks/review/SKILL.md": "Documents review."},
    )
    installs = {
        "dev@tjentic": Installation(dev, "a" * 40),
        "documentation@tjentic": Installation(documentation, "c" * 40),
    }

    assert review(forge, installs=installs) == 0

    assert '<procedure name="dev:review">' in str(forge.calls()[1]["stdin"])


def test_review_keeps_claude_away_from_the_checkout_s_settings(forge: Forge) -> None:
    assert review(forge) == 0

    for call in forge.calls():
        args = _strings(call, "args")
        assert args[args.index("--setting-sources") + 1] == ""
        allowed = args[args.index("--allowedTools") + 1]
        assert "Read" not in allowed.split()
        refused = args[args.index("--disallowedTools") + 1]
        assert "Bash(git *--output*)" in refused
        assert "Bash(git *--no-index*)" in refused
