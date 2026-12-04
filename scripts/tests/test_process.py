import subprocess
import sys

import pytest

from native_hosts.process import scratch


@pytest.mark.skipif(sys.platform == "win32", reason="the native checks run on Linux")
def test_a_scratch_folder_ends_what_still_runs_in_it_before_it_goes() -> None:
    with scratch("tj-test-") as folder:
        # One process naming the folder, as a detached runtime names its state folder.
        lingering = subprocess.Popen(
            [sys.executable, "-c", "import time; time.sleep(600)", str(folder)]
        )

    assert lingering.wait(timeout=10) == -9
    assert not folder.exists()
