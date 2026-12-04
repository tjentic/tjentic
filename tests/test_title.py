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
