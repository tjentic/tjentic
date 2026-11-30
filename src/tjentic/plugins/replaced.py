"""Name the marketplaces that the central `tjentic` marketplace replaced."""

REPLACED_MARKETPLACES = frozenset(
    {"tjentic-project", "tjentic-rust", "tjentic-python", "tjentic-learning"}
)


def is_replaced(identity: str) -> bool:
    """Whether `plugin@marketplace` comes from a marketplace that `tjentic` replaced."""
    return identity.partition("@")[2] in REPLACED_MARKETPLACES
