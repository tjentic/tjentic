import os
from pathlib import Path

import pytest
from fake_install import git

from tjentic.update.git import SourceError, head
from tjentic.update.installation import Source


def test_revision_is_matched_exactly(tmp_path: Path) -> None:
    source = tmp_path / "source.git"
    work = tmp_path / "work"
    git("init", "-q", "--bare", "--initial-branch=main", source, cwd=tmp_path)
    git("init", "-q", "--initial-branch=main", work, cwd=tmp_path)
    git("remote", "add", "origin", source, cwd=work)
    git("commit", "--allow-empty", "-qm", "main", cwd=work)
    main = git("rev-parse", "HEAD", cwd=work)
    git("checkout", "-q", "-b", "feature/main", cwd=work)
    git("commit", "--allow-empty", "-qm", "feature", cwd=work)
    feature = git("rev-parse", "HEAD", cwd=work)
    git("checkout", "-q", "main", cwd=work)
    git("commit", "--allow-empty", "-qm", "tagged", cwd=work)
    tagged = git("rev-parse", "HEAD", cwd=work)
    git("tag", "-a", "v1", "-m", "release", cwd=work)
    git("commit", "--allow-empty", "-qm", "later", cwd=work)
    later = git("rev-parse", "HEAD", cwd=work)
    git("push", "-q", "origin", "main", "feature/main", "v1", cwd=work)
    url = source.as_uri()

    environment = {"PATH": os.pathsep.join(os.get_exec_path())}

    assert head(Source(url, "main"), environment, tmp_path) == later
    assert head(Source(url, "feature/main"), environment, tmp_path) == feature
    assert head(Source(url, "v1"), environment, tmp_path) == tagged
    with pytest.raises(SourceError, match="no branch or tag named feature"):
        head(Source(url, "feature"), environment, tmp_path)
    assert main != feature != later
