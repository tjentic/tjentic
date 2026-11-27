import subprocess
from collections.abc import Sequence
from uuid import UUID


def launch(command: Sequence[str], session_id: UUID | None) -> int:
    args = list(command)
    if session_id is not None:
        args.extend(["--resume", str(session_id)])
    result = subprocess.run(args, check=False)
    return result.returncode if result.returncode >= 0 else 128 - result.returncode
