import pytest

from tjentic.errors import TjenticError
from tjentic.title import Title


@pytest.mark.parametrize(
    "title",
    [
        "",
        "   ",
        "https://github.com/tjentic/tjentic/issues/150",
        "Fix github.com/tjentic/tjentic/issues/150",
        "see www.example.com",
        "\x1b]0;evil\x07",
    ],
)
def test_an_empty_title_or_one_with_a_url_is_refused(title: str) -> None:
    with pytest.raises(TjenticError, match=r"--title|tab title"):
        Title(title)


def test_a_short_title_is_kept_with_single_spaces() -> None:
    assert Title("  Parser   review ").text == "Parser review"


def test_title_refuses_the_value_kitty_reads_as_the_senders_tab() -> None:
    with pytest.raises(TjenticError, match="reserves"):
        Title(" current ")


@pytest.mark.parametrize(
    "title",
    [
        "Closeout and tj recover",
        "C#12 pattern matching",
        "x" * 32,
        "one two three four five six",
    ],
)
def test_title_keeps_a_short_phrase(title: str) -> None:
    assert Title(title).text == title


@pytest.mark.parametrize(
    "title",
    [
        "one two three four five six seven",
        "x" * 33,
        "tjentic#150 Finished agents close themselves and tj recover reopens",
        "tjentic#150",
        "#150",
        "1234",
    ],
)
def test_title_refuses_what_a_tab_cannot_show_or_say(title: str) -> None:
    with pytest.raises(TjenticError, match="tab title"):
        Title(title)
