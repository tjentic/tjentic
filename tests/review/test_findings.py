import pytest

from tjentic.review.findings import (
    SCHEMA,
    Findings,
    Kind,
    ReviewIncompleteError,
    State,
    prompt,
)

FINDING = {
    "file": "app.py",
    "line": 3,
    "kind": "standards",
    "severity": "LOW",
    "convention": "python:testing",
    "summary": "No test.",
    "consequence": "A regression ships.",
    "native": None,
}


def _result(*findings: dict[str, object]) -> dict[str, object]:
    return {"findings": list(findings), "dismissed": [], "gaps": []}


def test_findings_parse_reads_every_field() -> None:
    found = Findings.parse(
        {
            **_result(FINDING),
            "dismissed": [{"native": 1, "reason": "Not a defect."}],
            "gaps": ["Did not run it."],
        }
    )

    [finding] = found.findings
    assert finding.kind is Kind.STANDARDS
    assert finding.location == "app.py:3"
    assert found.dismissed[0].native == 1
    assert found.gaps == ("Did not run it.",)


@pytest.mark.parametrize(
    "result",
    [
        {"findings": [], "dismissed": []},
        {**_result(), "extra": []},
        _result({**FINDING, "line": "3"}),
        _result({**FINDING, "line": True}),
        _result({**FINDING, "kind": "nit"}),
        _result({**FINDING, "severity": "important"}),
        _result({key: value for key, value in FINDING.items() if key != "native"}),
        {**_result(), "dismissed": [{"native": None, "reason": "x"}]},
        [],
    ],
)
def test_findings_parse_refuses_anything_outside_the_schema(result: object) -> None:
    with pytest.raises(ReviewIncompleteError, match="reviewer returned"):
        Findings.parse(result)


@pytest.mark.parametrize(
    ("kind", "state"),
    [
        ("defect", State.FAILURE),
        ("standards", State.FAILURE),
        ("preference", State.SUCCESS),
    ],
)
def test_findings_state_blocks_on_defects_and_standards(
    kind: str, state: State
) -> None:
    assert Findings.parse(_result({**FINDING, "kind": kind})).state is state


def test_findings_state_passes_with_no_findings() -> None:
    assert Findings.parse(_result()).state is State.SUCCESS


def test_schema_requires_every_property_for_codex() -> None:
    def check(node: object) -> None:
        if isinstance(node, dict):
            if node.get("type") == "object":
                assert node["required"] == list(node["properties"])
                assert node["additionalProperties"] is False
            for value in node.values():
                check(value)

    check(SCHEMA)


def test_prompt_holds_the_range_native_output_conventions_and_procedure() -> None:
    text = prompt(
        "a..b",
        "[P1] wrong",
        '<convention name="p:c">\nRule.\n</convention>',
        ("dev:review", "Steps."),
    )

    assert "a..b" in text
    assert "<native-review>\n[P1] wrong\n</native-review>" in text
    assert '<convention name="p:c">' in text
    assert '<procedure name="dev:review">\nSteps.\n</procedure>' in text


def test_prompt_without_standards_has_no_conventions_or_procedure() -> None:
    text = prompt("a..b", "No issues.", "", None)

    assert "<convention" not in text
    assert "<procedure" not in text
