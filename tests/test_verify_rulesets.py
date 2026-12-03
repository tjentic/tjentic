from typing import Any

import pytest
import verify_rulesets

RENOVATE = {
    "actor_id": 2740,
    "actor_type": "Integration",
    "bypass_mode": "pull_request",
}
REQUIRED = ["Renovate automerge", "review"]


def ruleset(
    checks: list[str], bypass: list[dict[str, Any]] | None = None
) -> dict[str, Any]:
    body: dict[str, Any] = {
        "id": 7,
        "name": "main",
        "target": "branch",
        "enforcement": "active",
        "conditions": {"ref_name": {"include": ["~DEFAULT_BRANCH"], "exclude": []}},
        "rules": [
            {"type": "deletion"},
            {"type": "non_fast_forward"},
            {"type": "pull_request", "parameters": {}},
            {
                "type": "required_status_checks",
                "parameters": {
                    "required_status_checks": [{"context": check} for check in checks]
                },
            },
        ],
        "created_at": "x",
    }
    if bypass is not None:
        body["bypass_actors"] = bypass
    return body


def serve(
    monkeypatch: pytest.MonkeyPatch,
    full: dict[str, Any],
    *,
    ran: list[str],
) -> None:
    """Answer the API calls `problems_with` makes for one repository."""
    rules = full["rules"]

    def answer(path: str) -> Any:  # noqa: ANN401 - canned JSON of any shape
        if path.endswith("/rules/branches/main"):
            return rules
        if path.endswith("/rulesets"):
            return [{"id": 7, "target": "branch", "enforcement": "active"}]
        if path.endswith("/rulesets/7"):
            return full
        if "/pulls?" in path:
            return [{"merged_at": "t", "head": {"sha": "abc"}}]
        if path.endswith("/check-runs?per_page=100"):
            return {"check_runs": [{"name": name} for name in ran]}
        if path.endswith("/status"):
            return {"statuses": []}
        raise AssertionError(path)

    monkeypatch.setattr(verify_rulesets, "api", answer)


def test_a_repository_requiring_review_with_the_renovate_bypass_holds(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    serve(monkeypatch, ruleset(REQUIRED, [RENOVATE]), ran=["Renovate automerge"])

    assert verify_rulesets.problems_with("repo", "main") == []


def test_a_missing_review_is_a_problem(monkeypatch: pytest.MonkeyPatch) -> None:
    serve(
        monkeypatch,
        ruleset(["Renovate automerge"], [RENOVATE]),
        ran=["Renovate automerge"],
    )

    assert verify_rulesets.problems_with("repo", "main") == [
        "main does not require the 'review' status"
    ]


@pytest.mark.parametrize(
    "bypass",
    [
        [],
        [{**RENOVATE, "bypass_mode": "always"}],
        [{**RENOVATE, "actor_id": 1}],
        [
            RENOVATE,
            {"actor_id": 5, "actor_type": "RepositoryRole", "bypass_mode": "always"},
        ],
    ],
)
def test_any_bypass_but_the_renovate_app_for_pull_requests_is_a_problem(
    monkeypatch: pytest.MonkeyPatch, bypass: list[dict[str, Any]]
) -> None:
    serve(monkeypatch, ruleset(REQUIRED, bypass), ran=["Renovate automerge"])

    problems = verify_rulesets.problems_with("repo", "main")

    assert len(problems) == 1
    assert "not exactly the Renovate app" in problems[0]


def test_a_token_that_cannot_see_bypass_actors_checks_the_rest(
    monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    serve(monkeypatch, ruleset(REQUIRED), ran=["Renovate automerge"])

    assert verify_rulesets.problems_with("repo", "main") == []
    assert "skipped the bypass actors" in capsys.readouterr().out


def test_review_need_not_have_run_on_the_latest_merged_pull_request(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    serve(monkeypatch, ruleset(REQUIRED, [RENOVATE]), ran=[])

    assert verify_rulesets.problems_with("repo", "main") == [
        "main requires 'Renovate automerge', which did not run on its latest "
        "merged pull request"
    ]
