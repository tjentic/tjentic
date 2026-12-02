import subprocess
from pathlib import Path

import pytest

from tjentic.cli import main
from tjentic.errors import TjenticError
from tjentic.hosts.codex.options import interactive_options
from tjentic.hosts.host import Host
from tjentic.references import Reference, Repository
from tjentic.tab_title import checked_title, tab_title, truncate
from tjentic.watch.native import Watch

ISSUE = Reference(Repository("tjentic", "tjentic"), 150)
TITLE = "Finished agents close themselves and tj recover reopens"


@pytest.fixture
def root(tmp_path: Path) -> Path:
    (tmp_path / ".tjentic").mkdir()
    (tmp_path / ".tjentic" / "tracker.toml").write_text(
        '[trackers.main]\nprovider = "github"\nrepository = "tjentic/tjentic"\n',
        encoding="utf-8",
    )
    return tmp_path


@pytest.mark.parametrize(
    "name",
    [
        "https://github.com/tjentic/tjentic/issues/150",
        "https://github.com/tjentic/tjentic/pull/150",
        "tjentic/tjentic#150",
        "tjentic#150",
        "#150",
    ],
)
def test_every_spelling_of_an_item_gets_the_same_tab_title(
    root: Path, monkeypatch: pytest.MonkeyPatch, name: str
) -> None:
    asked: list[Reference] = []

    def read(reference: Reference) -> str:
        asked.append(reference)
        return TITLE

    monkeypatch.setattr("tjentic.tab_title.issue_title", read)

    assert tab_title(root, name, None) == f"tjentic#150 {TITLE}"
    assert asked == [ISSUE]


@pytest.mark.parametrize(
    "failure", [None, OSError("no gh"), subprocess.TimeoutExpired("gh", 10)]
)
def test_an_unreadable_title_leaves_the_short_reference_alone(
    root: Path, monkeypatch: pytest.MonkeyPatch, failure: Exception | None
) -> None:
    def read(reference: Reference) -> str | None:
        if failure is not None:
            raise failure
        return None

    monkeypatch.setattr("tjentic.tab_title.issue_title", read)

    assert (
        tab_title(root, "https://github.com/tjentic/tjentic/issues/150", None)
        == "tjentic#150"
    )


def test_a_long_item_title_is_cut_at_a_word_boundary(
    root: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    long = "Finished agents close themselves and tj recover reopens the tab " * 3
    monkeypatch.setattr("tjentic.tab_title.issue_title", lambda _: long)

    title = tab_title(root, "#150", None)

    assert len(title) <= 70
    assert title.endswith("…")
    assert title.startswith("tjentic#150 Finished agents close themselves")
    assert not title.removesuffix("…").endswith(("th", "t"))


def test_truncation_keeps_short_text_and_a_single_long_word() -> None:
    assert truncate("short title") == "short title"
    assert truncate("x" * 100, 10) == "x" * 9 + "…"
    assert truncate("alpha beta gamma", 12) == "alpha beta…"
    assert truncate("alpha beta gamma", 11) == "alpha beta…"


def test_a_task_uses_the_title_stored_with_it(root: Path) -> None:
    assert tab_title(root, "Review the parser change", "Parser review") == (
        "Parser review"
    )


def test_a_task_stored_without_a_title_never_shows_a_url(root: Path) -> None:
    assert tab_title(root, "See https://example.com/x", None) == "Handoff"


@pytest.mark.parametrize(
    "title",
    [
        "",
        "   ",
        "https://github.com/tjentic/tjentic/issues/150",
        "Fix github.com/tjentic/tjentic/issues/150",
        "see www.example.com",
    ],
)
def test_an_empty_title_or_one_with_a_url_is_refused(title: str) -> None:
    with pytest.raises(TjenticError, match=r"--title|tab title"):
        checked_title(title)


def test_a_short_title_is_kept_with_single_spaces() -> None:
    assert checked_title("  Parser   review ") == "Parser review"


@pytest.mark.parametrize(
    "arguments",
    [
        ["handoff", "Review the parser"],
        ["handoff", "Review the parser", "--title", " "],
        ["handoff", "Review the parser", "--title", "https://example.com/a"],
    ],
)
def test_a_task_handoff_without_a_usable_title_is_refused(
    arguments: list[str], capsys: pytest.CaptureFixture[str]
) -> None:
    with pytest.raises(SystemExit, match="2"):
        main([*arguments, "--lane", "L4", "--reason", "Specific scope."])

    assert "--title" in capsys.readouterr().err


def test_claude_starts_without_writing_the_tab_title() -> None:
    assert (
        Host.CLAUDE.child_environment({}, None)["CLAUDE_CODE_DISABLE_TERMINAL_TITLE"]
        == "1"
    )
    assert "CLAUDE_CODE_DISABLE_TERMINAL_TITLE" not in Host.CODEX.child_environment({})


def test_codex_starts_without_writing_the_tab_title(tmp_path: Path) -> None:
    watch = Watch(Host.CODEX, tmp_path, tmp_path, tmp_path / "listener", tmp_path)

    options = interactive_options(watch, tmp_path)

    assert options[options.index("tui.terminal_title=[]") - 1] == "-c"
