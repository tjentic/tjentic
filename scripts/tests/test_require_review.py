import json
from pathlib import Path
from typing import Any

import pytest

import require_review

RENOVATE = {
    "actor_id": 2740,
    "actor_type": "Integration",
    "bypass_mode": "pull_request",
}


def ruleset(checks: list[str], bypass: list[dict[str, Any]]) -> dict[str, Any]:
    return {
        "id": 7,
        "name": "main",
        "target": "branch",
        "enforcement": "active",
        "conditions": {"ref_name": {"include": ["~DEFAULT_BRANCH"], "exclude": []}},
        "rules": [
            {"type": "deletion"},
            {
                "type": "required_status_checks",
                "parameters": {
                    "required_status_checks": [{"context": check} for check in checks]
                },
            },
        ],
        "bypass_actors": bypass,
        "created_at": "x",
    }


def test_requiring_review_adds_it_and_the_renovate_bypass_once() -> None:
    changed = require_review.with_review(ruleset(["Renovate automerge"], []))

    checks = changed["rules"][1]["parameters"]["required_status_checks"]
    assert checks == [{"context": "Renovate automerge"}, {"context": "review"}]
    assert changed["bypass_actors"] == [RENOVATE]
    assert "created_at" not in changed
    assert require_review.with_review(changed) == changed


@pytest.fixture
def puts(monkeypatch: pytest.MonkeyPatch) -> list[dict[str, Any]]:
    sent: list[dict[str, Any]] = []
    monkeypatch.setattr(
        require_review, "put", lambda _repository, _id, body: sent.append(body)
    )
    monkeypatch.setattr(
        require_review,
        "active_rulesets",
        lambda _repository, _branch: [ruleset(["Renovate automerge"], [])],
    )
    return sent


def test_requiring_saves_the_old_ruleset_and_restoring_writes_it_back(
    monkeypatch: pytest.MonkeyPatch, puts: list[dict[str, Any]], tmp_path: Path
) -> None:
    current = [ruleset(["Renovate automerge"], [])]
    monkeypatch.setattr(require_review, "api", lambda _path: current[0])
    require_review.require("repo", "main", tmp_path, dry_run=False)
    current[0] = require_review.with_review(current[0]) | {"id": 7}

    saved = tmp_path / "repo.json"
    assert json.loads(saved.read_text(encoding="utf-8"))["bypass_actors"] == []
    assert puts[0]["bypass_actors"] == [RENOVATE]

    require_review.restore(saved, dry_run=False, force=False)

    assert puts[1]["bypass_actors"] == []
    assert not saved.exists()


def test_a_dry_run_writes_nothing(
    monkeypatch: pytest.MonkeyPatch, puts: list[dict[str, Any]], tmp_path: Path
) -> None:
    monkeypatch.setattr(require_review, "api", lambda _path: ruleset([], []))
    require_review.require("repo", "main", tmp_path, dry_run=True)
    (tmp_path / "other.json").write_text(json.dumps(ruleset([], [])), encoding="utf-8")
    require_review.restore(tmp_path / "other.json", dry_run=True, force=True)

    assert puts == []
    assert [path.name for path in tmp_path.iterdir()] == ["other.json"]


def test_an_unrestored_save_is_never_overwritten(
    puts: list[dict[str, Any]], tmp_path: Path
) -> None:
    require_review.require("repo", "main", tmp_path, dry_run=False)

    with pytest.raises(SystemExit, match="never restored"):
        require_review.require("repo", "main", tmp_path, dry_run=False)
    assert len(puts) == 1


def test_a_refused_update_leaves_no_save_so_a_rerun_can_try_again(
    monkeypatch: pytest.MonkeyPatch, puts: list[dict[str, Any]], tmp_path: Path
) -> None:
    def refuse(repository: str, _id: int, _body: dict[str, Any]) -> None:
        raise SystemExit(f"{repository}: GitHub refused the update")

    monkeypatch.setattr(require_review, "put", refuse)

    with pytest.raises(SystemExit, match="refused"):
        require_review.require("repo", "main", tmp_path, dry_run=False)
    assert list(tmp_path.iterdir()) == []
    assert puts == []


def test_an_update_whose_reply_was_lost_after_it_applied_keeps_its_save(
    monkeypatch: pytest.MonkeyPatch, tmp_path: Path
) -> None:
    current = [ruleset(["Renovate automerge"], [])]

    def apply_then_lose_reply(repository: str, _id: int, body: dict[str, Any]) -> None:
        current[0] = {**current[0], **body}
        raise SystemExit(f"{repository}: no reply")

    monkeypatch.setattr(require_review, "put", apply_then_lose_reply)
    monkeypatch.setattr(
        require_review, "active_rulesets", lambda _repository, _branch: current
    )

    with pytest.raises(SystemExit, match="no reply"):
        require_review.require("repo", "main", tmp_path, dry_run=False)
    saved = json.loads((tmp_path / "repo.json").read_text(encoding="utf-8"))
    assert saved["bypass_actors"] == []


def test_a_ruleset_changed_since_the_rollout_is_restored_only_when_forced(
    monkeypatch: pytest.MonkeyPatch, puts: list[dict[str, Any]], tmp_path: Path
) -> None:
    saved = tmp_path / "repo.json"
    saved.write_text(json.dumps(ruleset(["Renovate automerge"], [])), encoding="utf-8")
    later = require_review.with_review(ruleset(["Renovate automerge"], []))
    later["rules"][1]["parameters"]["required_status_checks"].append({"context": "x"})
    monkeypatch.setattr(require_review, "api", lambda _path: later | {"id": 7})

    with pytest.raises(SystemExit, match="changed after the rollout"):
        require_review.restore(saved, dry_run=False, force=False)
    assert puts == []

    require_review.restore(saved, dry_run=False, force=True)

    assert len(puts) == 1


def test_a_restore_goes_on_past_a_changed_ruleset_and_fails_at_the_end(
    monkeypatch: pytest.MonkeyPatch,
    puts: list[dict[str, Any]],
    tmp_path: Path,
    capsys: pytest.CaptureFixture[str],
) -> None:
    folder = tmp_path / "tjentic" / "rulesets"
    folder.mkdir(parents=True)
    saved = ruleset(["Renovate automerge"], [])
    for name in ("a", "b"):
        (folder / f"{name}.json").write_text(json.dumps(saved), encoding="utf-8")
    kept = require_review.with_review(saved)
    changed = {**kept, "rules": [*kept["rules"], {"type": "deletion"}]}
    monkeypatch.setenv("XDG_CACHE_HOME", str(tmp_path))
    monkeypatch.setattr(
        require_review,
        "api",
        lambda path: changed if "/a/" in path else kept,
    )
    monkeypatch.setattr("sys.argv", ["require_review.py", "--restore"])

    assert require_review.main() == 1

    assert len(puts) == 1
    assert (folder / "a.json").exists()
    assert not (folder / "b.json").exists()
    assert "a: not restored" in capsys.readouterr().err


def test_force_without_restore_or_without_a_save_is_refused(
    monkeypatch: pytest.MonkeyPatch, tmp_path: Path
) -> None:
    monkeypatch.setenv("XDG_CACHE_HOME", str(tmp_path))

    monkeypatch.setattr("sys.argv", ["require_review.py", "--force", "repo"])
    with pytest.raises(SystemExit, match="2"):
        require_review.main()

    monkeypatch.setattr("sys.argv", ["require_review.py", "--restore", "--force", "x"])
    with pytest.raises(SystemExit, match="2"):
        require_review.main()
