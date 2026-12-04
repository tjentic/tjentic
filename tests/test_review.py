import argparse
import json
import os
import signal
import subprocess
import sys
import threading
import time
from collections.abc import Mapping
from importlib.metadata import distribution
from pathlib import Path

import pytest

from tjentic import cli
from tjentic.cli import main
from tjentic.errors import TjenticError
from tjentic.hosts.host import Host
from tjentic.plugins.startup import Installation
from tjentic.review import run
from tjentic.update.installation import Installation as Build
from tjentic.update.installation import Origin

pytestmark = pytest.mark.skipif(
    sys.platform == "win32", reason="the fake listener is a script with a shebang"
)


def _listener(tmp_path: Path, code: int) -> Path:
    """A `tj-listener` that records its arguments and folder, then exits."""
    script = tmp_path / "tj-listener"
    script.write_text(
        f"#!{sys.executable}\n"
        "import json, os, sys\n"
        "record = {'args': sys.argv[1:], 'cwd': os.getcwd()}\n"
        f"open({str(tmp_path / 'call.json')!r}, 'w').write(json.dumps(record))\n"
        f"sys.exit({code})\n",
        encoding="utf-8",
    )
    script.chmod(0o755)
    return script


def _installs(tmp_path: Path) -> Mapping[str, Installation]:
    return {
        "python@tjentic": Installation(tmp_path / "python", "b" * 40),
        "dev@tjentic": Installation(tmp_path / "dev", "a" * 40),
    }


def test_review_passes_the_client_and_each_checked_plugin_to_the_listener(
    tmp_path: Path,
) -> None:
    checked = []

    def verified(
        host: Host, directory: Path, environment: Mapping[str, str]
    ) -> Mapping[str, Installation]:
        checked.append((host, directory))
        return _installs(tmp_path)

    code = run(
        argparse.Namespace(pull_request="o/r#7", host=Host.CLAUDE),
        tmp_path,
        {},
        listener=_listener(tmp_path, 1),
        verified=verified,
        state=tmp_path / "state",
        config=tmp_path / "config",
    )

    assert code == 1
    assert checked == [(Host.CLAUDE, tmp_path)]
    call = json.loads((tmp_path / "call.json").read_text(encoding="utf-8"))
    assert call["args"] == [
        "--state",
        str(tmp_path / "state"),
        "review",
        "o/r#7",
        "--host",
        "claude",
        "--config",
        str(tmp_path / "config"),
        "--plugin",
        f"dev@tjentic={'a' * 40}={tmp_path / 'dev'}",
        "--plugin",
        f"python@tjentic={'b' * 40}={tmp_path / 'python'}",
    ]
    assert call["cwd"] == str(tmp_path)
    assert signal.getsignal(signal.SIGINT) is signal.default_int_handler


def test_review_refuses_codex_before_checking_its_plugins(tmp_path: Path) -> None:
    checked = []

    def verified(
        host: Host, directory: Path, environment: Mapping[str, str]
    ) -> Mapping[str, Installation]:
        checked.append(host)
        return {}

    with pytest.raises(TjenticError, match="can't review with Codex yet"):
        run(
            argparse.Namespace(pull_request="7", host=Host.CODEX),
            tmp_path,
            {},
            listener=_listener(tmp_path, 0),
            verified=verified,
            state=tmp_path,
            config=tmp_path,
        )

    assert checked == []
    assert not (tmp_path / "call.json").exists()


def test_review_takes_the_session_s_client_and_needs_one_outside_a_session(
    tmp_path: Path,
) -> None:
    listener = _listener(tmp_path, 0)
    args = argparse.Namespace(pull_request="7", host=None)

    assert (
        run(
            args,
            tmp_path,
            {"CLAUDECODE": "1"},
            listener=listener,
            verified=lambda *_: {},
            state=tmp_path,
            config=tmp_path,
        )
        == 0
    )

    call = json.loads((tmp_path / "call.json").read_text(encoding="utf-8"))
    assert call["args"] == [
        "--state",
        str(tmp_path),
        "review",
        "7",
        "--host",
        "claude",
        "--config",
        str(tmp_path),
    ]
    with pytest.raises(TjenticError, match="pass --host"):
        run(
            args,
            tmp_path,
            {},
            listener=listener,
            verified=lambda *_: {},
            state=tmp_path,
            config=tmp_path,
        )


def _stoppable(tmp_path: Path, *also: signal.Signals) -> tuple[Path, Path, Path]:
    """A `tj-listener` that says it's ready, then records a SIGINT, a SIGTERM or one of
    `also` and dies of it."""
    script = tmp_path / "tj-listener"
    ready = tmp_path / "ready"
    stopped = tmp_path / "stopped"
    handled = "".join(f"signal.signal({int(number)}, stop)\n" for number in also)
    script.write_text(
        f"#!{sys.executable}\n"
        "import os, signal, sys, time\n"
        "def stop(number, frame):\n"
        f"    open({str(stopped)!r}, 'w').close()\n"
        "    os.kill(os.getpid(), signal.SIGKILL)\n"
        "signal.signal(signal.SIGINT, stop)\n"
        "signal.signal(signal.SIGTERM, stop)\n"
        f"{handled}"
        f"open({str(ready)!r}, 'w').close()\n"
        "time.sleep(60)\n",
        encoding="utf-8",
    )
    script.chmod(0o755)
    return script, ready, stopped


def _wait_for(path: Path) -> None:
    """Wait for the stand-in listener to write `path`, failing the test after about
    30 seconds. The stand-in's own output is in the test's captured output."""
    for _ in range(600):
        if path.exists():
            return
        time.sleep(0.05)
    pytest.fail(f"the stand-in listener never wrote {path.name}")


@pytest.mark.parametrize("stop", [signal.SIGINT, signal.SIGTERM])
def test_review_hands_a_stop_to_the_listener_and_exits_2_when_it_is_killed(
    tmp_path: Path, stop: signal.Signals
) -> None:
    script, ready, stopped = _stoppable(tmp_path)

    def terminate() -> None:
        _wait_for(ready)
        os.kill(os.getpid(), stop)

    threading.Thread(target=terminate, daemon=True).start()
    code = run(
        argparse.Namespace(pull_request="7", host=Host.CLAUDE),
        tmp_path,
        {},
        listener=script,
        verified=lambda *_: {},
        state=tmp_path,
        config=tmp_path,
    )

    assert code == 2
    assert stopped.exists()
    assert signal.getsignal(signal.SIGTERM) is signal.SIG_DFL
    assert signal.getsignal(signal.SIGINT) is signal.default_int_handler


# The stops a terminal or the system sends. Windows has no SIGHUP.
STOPS = [signal.SIGINT, signal.SIGTERM]
if sys.platform != "win32":
    STOPS.append(signal.SIGHUP)


@pytest.mark.parametrize("stop", STOPS)
def test_status_hands_a_stop_to_the_listener_and_waits_for_it(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, stop: signal.Signals
) -> None:
    # `tj status` and `tj finish` reach the listener as `tj review` does.
    script, ready, stopped = _stoppable(tmp_path, stop)
    monkeypatch.setattr(cli, "listener_path", lambda: script)

    def terminate() -> None:
        _wait_for(ready)
        os.kill(os.getpid(), stop)

    threading.Thread(target=terminate, daemon=True).start()
    code = cli.work(argparse.Namespace(command="status"), tmp_path, {})

    # Killed by the signal it was handed, once it had recorded it.
    assert code < 0
    assert stopped.exists()
    assert signal.getsignal(signal.SIGTERM) is signal.SIG_DFL


def test_a_stop_while_the_listener_starts_still_reaches_it(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    script, ready, stopped = _stoppable(tmp_path)
    start = subprocess.Popen

    def stopped_while_starting(
        command: list[str], cwd: Path, env: Mapping[str, str], creationflags: int
    ) -> subprocess.Popen[bytes]:
        child = start(command, cwd=cwd, env=env, creationflags=creationflags)
        _wait_for(ready)
        os.kill(os.getpid(), signal.SIGTERM)
        return child

    monkeypatch.setattr(subprocess, "Popen", stopped_while_starting)
    code = run(
        argparse.Namespace(pull_request="7", host=Host.CLAUDE),
        tmp_path,
        {},
        listener=script,
        verified=lambda *_: {},
        state=tmp_path,
        config=tmp_path,
    )

    assert code == 2
    assert stopped.exists()


def test_a_review_that_tj_refuses_before_it_starts_exits_2(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
) -> None:
    for variable in ("CLAUDECODE", "CLAUDE_CODE_SESSION_ID", "CODEX_THREAD_ID"):
        monkeypatch.delenv(variable, raising=False)
    monkeypatch.setenv("XDG_STATE_HOME", str(tmp_path / "state"))
    monkeypatch.setenv("XDG_CONFIG_HOME", str(tmp_path / "config"))
    build = Build(
        Origin.EDITABLE, "", None, tmp_path, tmp_path, distribution("tjentic")
    )

    assert main(["review", "7"], installation=build) == 2
    assert "pass --host claude" in capsys.readouterr().err
