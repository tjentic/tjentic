import pytest

from tjentic.references import (
    Reference,
    Repository,
    find_references,
    is_reference,
    mentions_reference,
)

PAPER = Repository("paper", "widget")
ISSUE = Reference(PAPER, 150)


@pytest.mark.parametrize(
    "text",
    [
        "https://github.com/paper/widget/issues/150",
        "http://github.com/paper/widget/issues/150",
        "https://github.com/Paper/Widget/pull/150",
        "https://github.com/paper/widget/pull/150/files",
        "github.com/paper/widget/issues/150",
        "www.github.com/paper/widget/pull/150",
        "https://www.github.com/paper/widget/issues/150",
        "https://api.github.com/repos/paper/widget/issues/150",
        "https://api.github.com/repos/Paper/Widget/pulls/150",
        "paper/widget#150",
        "Paper/Widget#150",
        "widget#150",
        "#150",
        "Review (#150).",
        "See https://github.com/paper/widget/issues/150#issuecomment-9 for why",
    ],
)
def test_every_spelling_of_an_issue_is_the_same_reference(text: str) -> None:
    assert find_references(text, [PAPER]) == {ISSUE}


@pytest.mark.parametrize(
    "text",
    [
        "Review the parser change",
        "issue 150",
        "#",
        "C#",
        "version 1.5#beta",
        "https://github.com/paper/widget/issues",
        "https://example.com/paper/widget/issues/150",
        "https://notgithub.com/paper/widget/issues/150",
        "https://api.github.com/paper/widget/issues/150",
    ],
)
def test_text_without_a_github_reference_names_none(text: str) -> None:
    assert find_references(text, [PAPER]) == set()


def test_a_repository_prefix_names_only_a_selected_repository_with_that_name() -> None:
    gadget = Repository("paper", "gadget")
    assert find_references("gadget#150", [PAPER, gadget]) == {Reference(gadget, 150)}
    # No selected repository is called dev-standards, so this is another project's.
    assert find_references("dev-standards#150", [PAPER]) == set()
    assert find_references("#150", [PAPER, gadget]) == {
        ISSUE,
        Reference(gadget, 150),
    }
    assert find_references("#150", []) == set()


def test_an_owner_and_name_name_their_repository_even_if_not_selected() -> None:
    assert find_references("paper/gadget#150 and #7", [PAPER]) == {
        Reference(Repository("paper", "gadget"), 150),
        Reference(PAPER, 7),
    }


def test_a_reference_is_found_among_other_words_or_alone() -> None:
    assert mentions_reference("Fix #150 soon")
    assert not mentions_reference("Fix the parser")
    assert is_reference(" #150 ")
    assert not is_reference("Fix #150")
