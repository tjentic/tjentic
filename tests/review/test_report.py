from tjentic.review.checkout import Candidate
from tjentic.review.findings import Findings
from tjentic.review.report import Reviewer, body, failed, reviewing, verdict
from tjentic.review.selection import Plugin, Procedure, Standards

CANDIDATE = Candidate("a" * 40, "b" * 40)
REVIEWER = Reviewer("Claude Code", "sonnet", "high")
FINDING = {
    "file": "app.py",
    "line": None,
    "kind": "defect",
    "severity": "HIGH",
    "convention": None,
    "summary": "A | B.",
    "consequence": "Breaks.",
    "native": 0,
}


def test_description_fits_github_s_limit() -> None:
    assert len(failed("x" * 500)) == 140
    assert (
        reviewing(CANDIDATE, REVIEWER)
        == "TJ is reviewing aaaaaaa..bbbbbbb with Claude Code"
    )


def test_verdict_counts_defects_and_standards() -> None:
    findings = Findings.parse(
        {
            "findings": [FINDING, FINDING, {**FINDING, "kind": "standards"}],
            "dismissed": [],
            "gaps": [],
        }
    )

    assert verdict(CANDIDATE, findings) == (
        "3 blocking findings in aaaaaaa..bbbbbbb: 2 defects, 1 standards"
    )


def test_body_names_the_head_range_plugins_and_dropped_findings() -> None:
    findings = Findings.parse(
        {
            "findings": [FINDING, {**FINDING, "kind": "preference"}],
            "dismissed": [{"native": 2, "reason": "Not real."}],
            "gaps": ["Not run."],
        }
    )
    standards = Standards(
        (Plugin("dev@tjentic", "c" * 40),), "", Procedure("dev:review", "Steps.")
    )

    text = body(CANDIDATE, REVIEWER, standards, findings, "native output")

    assert f"`{'b' * 40}`" in text
    assert f"`{'a' * 40}..{'b' * 40}`" in text
    assert "Procedure: dev:review." in text
    assert f"`dev@tjentic` at `{'c' * 12}`" in text
    assert "**1 blocking findings.**" in text
    assert "A \\| B. Breaks." in text
    assert "- 2: Not real." in text
    assert "- Not run." in text
    assert "native output" in text
