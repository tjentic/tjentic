from tjentic.review.checkout import Candidate
from tjentic.review.findings import Findings
from tjentic.review.report import Reviewer, body, failed, reviewing, verdict
from tjentic.review.selection import Plugin, Procedure, Standards
from tjentic.workflows.lanes import Lane

CANDIDATE = Candidate("a" * 40, "b" * 40)
REVIEWER = Reviewer("Claude Code", Lane.L4, "sonnet", "high")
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
        "3 blocking findings in aaaaaaa..bbbbbbb: 2 defects, 1 standards finding"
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
    assert "**1 blocking finding.**" in text
    assert "A \\| B. Breaks." in text
    assert "- 2: Not real." in text
    assert "- Not run." in text
    assert "native output" in text


def test_body_keeps_reviewer_text_inside_its_cell_and_the_comment_limit() -> None:
    findings = Findings.parse(
        {
            "findings": [
                {
                    **FINDING,
                    "file": "a|b.py",
                    "convention": "p:x|y",
                    "summary": "@you <img> ![x](y) a\\\\|b",
                }
            ],
            "dismissed": [],
            "gaps": [],
        }
    )
    standards = Standards((), "", None)

    text = body(CANDIDATE, REVIEWER, standards, findings, "n" * 100_000)

    assert "(lane L4)" in text

    assert (
        "| a\\|b.py | defect | HIGH | p:x\\|y | "
        "@\u2060you &lt;img> !\\[x]\u2060(y) a\\\\\\\\\\|b Breaks. |" in text
    )
    assert len(text) < 65_536
    assert "TJ cut the rest" in text


def test_body_stays_under_github_s_limit_with_many_long_findings() -> None:
    long = {**FINDING, "summary": "x" * 3_000}
    findings = Findings.parse(
        {"findings": [long] * 60, "dismissed": [], "gaps": ["g" * 3_000] * 20}
    )

    text = body(CANDIDATE, REVIEWER, Standards((), "", None), findings, "n" * 9_000)

    assert len(text) < 65_536
    assert "more lines." in text
    assert "<details>" in text


def test_failed_description_is_one_line() -> None:
    assert failed("git fetch failed:\n  fatal: no") == (
        "Review did not finish: git fetch failed: fatal: no"
    )


def test_body_fences_the_built_in_output_past_its_longest_backtick_run() -> None:
    findings = Findings.parse({"findings": [], "dismissed": [], "gaps": []})
    native = "a" + "`" * 30_000

    text = body(CANDIDATE, REVIEWER, Standards((), "", None), findings, native)

    assert len(text) < 65_536
    assert "a[30000 backticks]" in text
    assert "\n```text\n" in text


def test_body_fence_outlasts_a_short_backtick_run() -> None:
    findings = Findings.parse({"findings": [], "dismissed": [], "gaps": []})

    text = body(CANDIDATE, REVIEWER, Standards((), "", None), findings, "x ```` y")

    assert "\n`````text\nx ```` y\n`````\n" in text
