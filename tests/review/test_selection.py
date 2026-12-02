from pathlib import Path

import pytest

from tjentic.errors import TjenticError
from tjentic.plugins.startup import Installation
from tjentic.review.selection import Choice, at_head, body


def _plugin(root: Path, files: dict[str, str]) -> Installation:
    for name, text in files.items():
        path = root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
    return Installation(root, "f" * 40)


def test_choice_reads_both_lines_and_falls_back_for_documents() -> None:
    assert Choice.read(None) == Choice()
    choice = Choice.read('review = "dev:review"\nmerge = "agents"\n')
    assert choice.procedure(documentation_only=True) == "dev:review"
    choice = Choice.read(
        'review = "dev:review"\nreview-documents = "documentation:review"\n'
    )
    assert choice.procedure(documentation_only=True) == "documentation:review"
    assert choice.procedure(documentation_only=False) == "dev:review"


@pytest.mark.parametrize(
    "text", ["review = 1\n", 'review = "review"\n', "review = [\n"]
)
def test_choice_refuses_a_malformed_setting(text: str) -> None:
    with pytest.raises(TjenticError, match=r"\.tjentic/config\.toml"):
        Choice.read(text)


@pytest.mark.parametrize(
    ("text", "expected"),
    [
        ("---\nname: x\n---\n\nRule.\n", "Rule."),
        ("---\nno closing line\nRule.", "---\nno closing line\nRule."),
        ("﻿---\r\nname: x\r\n---\r\nRule.\r\n", "Rule."),
    ],
)
def test_body_drops_frontmatter_by_the_line_rule(text: str, expected: str) -> None:
    assert body(text) == expected


def test_at_head_tags_each_convention_once_in_plugin_order(tmp_path: Path) -> None:
    installs = {
        "python@tjentic": _plugin(
            tmp_path / "python", {"skills/conventions/testing/SKILL.md": "Pytest."}
        ),
        "dev@tjentic": _plugin(
            tmp_path / "dev",
            {
                "skills/conventions/review-findings/SKILL.md": "Rate.",
                "skills/tasks/review/SKILL.md": "---\nname: review\n---\nReview.",
            },
        ),
    }

    standards = at_head(installs, Choice("dev:review"), documentation_only=False)

    assert standards.conventions == (
        '<convention name="dev:review-findings">\nRate.\n</convention>\n\n'
        '<convention name="python:testing">\nPytest.\n</convention>'
    )
    assert standards.procedure is not None
    assert standards.procedure.text == "Review."
    assert [plugin.identity for plugin in standards.plugins] == [
        "dev@tjentic",
        "python@tjentic",
    ]


def test_at_head_without_a_selection_is_empty() -> None:
    standards = at_head({}, Choice(), documentation_only=False)

    assert standards.conventions == ""
    assert standards.procedure is None
    assert standards.plugins == ()


def test_at_head_refuses_a_procedure_whose_plugin_is_not_selected(
    tmp_path: Path,
) -> None:
    installs = {"python@tjentic": _plugin(tmp_path / "python", {})}

    with pytest.raises(TjenticError, match="doesn't select the dev plugin"):
        at_head(installs, Choice("dev:review"), documentation_only=False)


def test_at_head_refuses_a_procedure_the_plugin_lacks(tmp_path: Path) -> None:
    installs = {"dev@tjentic": _plugin(tmp_path / "dev", {})}

    with pytest.raises(TjenticError, match="doesn't hold exactly once"):
        at_head(installs, Choice("dev:review"), documentation_only=False)
