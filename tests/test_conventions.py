import os
from pathlib import Path

import pytest

from tjentic.plugins.conventions import Convention, Conventions, ConventionsError


def test_conventions_come_out_by_plugin_then_name_in_tags() -> None:
    conventions = Conventions.collect(
        [
            Convention("rust", "testing", "T"),
            Convention("diesel", "persistence", "D"),
            Convention("rust", "naming", "N"),
        ]
    )

    assert str(conventions) == (
        '<convention name="diesel:persistence">\nD\n</convention>\n\n'
        '<convention name="rust:naming">\nN\n</convention>\n\n'
        '<convention name="rust:testing">\nT\n</convention>\n'
    )


def test_convention_loses_the_blank_lines_and_spaces_around_it() -> None:
    conventions = Conventions.collect([Convention("rust", "naming", "\n  \n# N\n\n")])

    assert str(conventions) == '<convention name="rust:naming">\n# N\n</convention>\n'


def test_conventions_of_nothing_are_empty() -> None:
    conventions = Conventions.collect([])

    assert not conventions
    assert str(conventions) == ""


def test_conventions_refuse_a_name_given_twice() -> None:
    with pytest.raises(ConventionsError, match="named python both have"):
        Conventions.collect(
            [Convention("python", "naming", "A"), Convention("python", "naming", "B")]
        )


@pytest.mark.parametrize(
    "items",
    [
        (Convention("rust", "testing", "T"), Convention("rust", "naming", "N")),
        (Convention("rust", "naming", "A"), Convention("rust", "naming", "B")),
    ],
)
def test_conventions_refuse_items_out_of_order_or_repeated(
    items: tuple[Convention, ...],
) -> None:
    with pytest.raises(ValueError, match="ordered and named once"):
        Conventions(items)


@pytest.mark.parametrize(
    ("plugin", "name"),
    [
        ("", "naming"),
        ("rust", ""),
        ("ru st", "naming"),
        ("rust", 'a"b'),
        ("a:b", "c"),
        ("rust", "\udcff"),
    ],
)
def test_convention_refuses_a_name_that_breaks_its_tag(plugin: str, name: str) -> None:
    with pytest.raises(ValueError, match="can't name a convention"):
        Convention(plugin, name, "text")


@pytest.mark.parametrize(
    ("skill", "after"),
    [
        (
            "---\nname: naming\ndescription: Use when.\n---\n\n# Naming\n",
            "\n# Naming\n",
        ),
        ("---\nname: naming\n--- \n---\nA rule.", "A rule."),
        ("---\n---", ""),
        # Only `\n` ends a line, so no line closes this frontmatter.
        ("---\nname: a\r---\nA rule.", "---\nname: a\r---\nA rule."),
        ("# Naming\n---\nA rule.\n", "# Naming\n---\nA rule.\n"),
        (
            "---\nname: naming\n# Naming, with no closing line\n",
            "---\nname: naming\n# Naming, with no closing line\n",
        ),
        ("--- \nname: naming\n---\n", "--- \nname: naming\n---\n"),
    ],
)
def test_convention_from_skill_leaves_out_frontmatter_as_the_rust_reader_does(
    skill: str, after: str
) -> None:
    assert Convention.from_skill("rust", "naming", skill).text == after


def test_conventions_file_is_named_by_its_text_and_rewritten_when_altered(
    tmp_path: Path,
) -> None:
    folder = tmp_path / "conventions"
    rules = Conventions.collect([Convention("rust", "naming", "N")])
    others = Conventions.collect([Convention("rust", "testing", "T")])

    first = rules.file(folder)
    first.write_text("edited since", encoding="utf-8")
    again = rules.file(folder)
    other = others.file(folder)

    assert again == first
    assert first.read_text(encoding="utf-8") == str(rules)
    assert other.read_text(encoding="utf-8") == str(others)
    assert sorted(folder.iterdir()) == sorted([first, other])


def test_conventions_file_keeps_the_one_a_concurrent_launch_holds_open(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    folder = tmp_path / "conventions"
    rules = Conventions.collect([Convention("rust", "naming", "N")])

    def refused(staged: Path, target: Path) -> Path:
        target.write_bytes(staged.read_bytes())
        raise PermissionError(13, "Access is denied")

    monkeypatch.setattr(Path, "replace", refused)

    path = rules.file(folder)

    assert path.read_text(encoding="utf-8") == str(rules)
    assert list(folder.iterdir()) == [path]


def test_conventions_file_leaves_nothing_behind_when_writing_fails(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    folder = tmp_path / "conventions"
    rules = Conventions.collect([Convention("rust", "naming", "N")])

    def full_disk(descriptor: int) -> None:
        raise OSError(28, "No space left on device")

    monkeypatch.setattr(os, "fsync", full_disk)

    with pytest.raises(ConventionsError, match="No space left on device"):
        rules.file(folder)
    assert list(folder.iterdir()) == []
