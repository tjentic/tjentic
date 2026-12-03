import sys
from collections.abc import Callable, Iterator
from contextlib import contextmanager
from pathlib import Path

from tjentic.errors import TjenticError


@contextmanager
def exclusive(path: Path, *, busy_message: str | None = None) -> Iterator[None]:
    """Release the cross-process lock on exit, including after a process crash."""
    with path.open("a+b") as lock:
        try:
            if sys.platform == "win32":
                import msvcrt

                lock.seek(0)
                msvcrt.locking(lock.fileno(), msvcrt.LK_NBLCK, 1)
            else:
                import fcntl

                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except OSError as error:
            raise TjenticError(
                busy_message or f"Another operation holds {path}."
            ) from error
        yield


@contextmanager
def wait(path: Path, *, on_wait: Callable[[], None]) -> Iterator[None]:
    """Hold the lock on `path`, blocking until another process releases it.

    `on_wait` runs first if another process holds the lock. POSIX only: the one caller
    refuses on Windows before it locks.
    """
    if sys.platform == "win32":
        raise NotImplementedError("A waiting lock is not available on Windows.")
    else:
        import fcntl

        with path.open("a+b") as lock:
            try:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                on_wait()
                fcntl.flock(lock, fcntl.LOCK_EX)
            yield
