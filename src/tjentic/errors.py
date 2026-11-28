class TjenticError(Exception):
    """A recovery request cannot safely be completed."""


class HostUnavailableError(TjenticError):
    """The native host executable is unavailable."""


class SessionNotFoundError(TjenticError):
    """The native host has no saved session matching this ID."""
