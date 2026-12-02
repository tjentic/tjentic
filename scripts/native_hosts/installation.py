"""Refuse a `tj` that updates itself, which a scratch run must not touch."""

import json
import re
import shutil
import subprocess
from pathlib import Path

PIN = re.compile(r"[0-9a-f]{7,40}")
RECORD = (
    "import importlib.metadata as metadata; "
    "print(metadata.distribution('tjentic').read_text('direct_url.json') or '')"
)


def refuse_tracking_tj(search_path: str) -> None:
    """Stop if the `tj` on `search_path` is a Git install that follows a branch or tag.

    Running that `tj` would build its source's latest commit and install it over the
    developer's real install, whatever scratch folders the script points it at.
    """
    launcher = shutil.which("tj", path=search_path)
    if launcher is None:
        return
    python = Path(launcher).resolve().with_name("python")
    text = subprocess.run(
        [python, "-I", "-c", RECORD],
        capture_output=True,
        text=True,
        encoding="utf-8",
        check=True,
    ).stdout.strip()
    record = json.loads(text) if text else {}
    vcs = record.get("vcs_info")
    if vcs is None or vcs.get("vcs") != "git":
        return
    revision = vcs.get("requested_revision") or ""
    # A hex name could also be a branch, so only a commit's own prefix is a pin.
    if PIN.fullmatch(revision) and vcs.get("commit_id", "").startswith(revision):
        return
    raise RuntimeError(
        f"{launcher} follows {record['url']} and updates itself before it starts a "
        "session, which would replace your real install. Install the candidate wheel "
        "in a scratch environment, as CI does, and put its bin folder first on PATH."
    )
