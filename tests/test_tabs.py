from pathlib import Path

import pytest

from tjentic.cli import main
from tjentic.hosts.codex.options import interactive_options
from tjentic.hosts.host import Host
from tjentic.tabs import title_for_item, truncate
from tjentic.watch.native import Watch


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
@pytest.mark.parametrize(
    "stored", ["Closeout and tj recover", "tjentic#150 Closeout and tj recover"]
)
def test_every_spelling_of_an_item_gets_the_same_tab_title(
    root: Path, name: str, stored: str
) -> None:
    assert title_for_item(root, name, stored) == "tjentic#150 Closeout and tj recover"


@pytest.mark.parametrize(
    "stored",
    ["#150 Closeout", "TJentic/TJentic#150: Closeout", "Tjentic#150 Closeout"],
)
def test_an_items_own_reference_is_shown_once_however_it_is_spelled(
    root: Path, stored: str
) -> None:
    assert title_for_item(root, "tjentic#150", stored) == "tjentic#150 Closeout"


@pytest.mark.parametrize("stored", ["C#12 pattern matching", "#142 regression fix"])
def test_an_items_title_keeps_words_that_only_look_like_a_reference(
    root: Path, stored: str
) -> None:
    assert title_for_item(root, "#150", stored) == f"tjentic#150 {stored}"


def test_an_items_reference_is_shown_once_without_a_tracker(tmp_path: Path) -> None:
    title = title_for_item(tmp_path, "tjentic#150", "TJentic#150: Closeout")

    assert title == "tjentic#150 Closeout"


def test_a_reference_no_tracker_resolves_leads_the_callers_words(
    tmp_path: Path,
) -> None:
    assert title_for_item(tmp_path, "AB#123", "Fix login") == "AB#123 Fix login"


def test_an_item_named_as_kittys_reserved_title_gets_the_fallback(root: Path) -> None:
    assert title_for_item(root, "current", None) == "Handoff"


def test_an_item_stored_without_a_title_shows_its_reference_alone(root: Path) -> None:
    assert (
        title_for_item(root, "https://github.com/tjentic/tjentic/issues/150", None)
        == "tjentic#150"
    )


def test_truncation_keeps_short_text_and_a_single_long_word() -> None:
    assert truncate("short title") == "short title"
    assert truncate("x" * 100, 10) == "x" * 9 + "…"
    assert truncate("alpha beta gamma", 12) == "alpha beta…"
    assert truncate("alpha beta gamma", 11) == "alpha beta…"


def test_a_task_uses_the_title_stored_with_it(root: Path) -> None:
    assert title_for_item(root, "Review the parser change", "Parser review") == (
        "Parser review"
    )


def test_a_task_stored_without_a_title_never_shows_a_url(root: Path) -> None:
    assert title_for_item(root, "See https://example.com/x", None) == "Handoff"


@pytest.mark.parametrize(
    "arguments",
    [
        ["handoff", "Review the parser", "--title", " "],
        ["handoff", "Review the parser", "--title", "https://example.com/a"],
    ],
)
def test_a_task_handoff_with_an_unusable_title_is_refused(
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
