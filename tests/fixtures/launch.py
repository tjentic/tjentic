"""Run `tj` against a fake install and record where it would replace itself."""

import json
import sys
from importlib.metadata import PathDistribution
from pathlib import Path
from typing import NoReturn

from tjentic.cli import main
from tjentic.update import Installation


def replace(program: str, argv: list[str]) -> NoReturn:
    Path(sys.argv[3]).write_text(json.dumps([program, argv]), encoding="utf-8")
    sys.exit(0)


installation = Installation.read(PathDistribution(Path(sys.argv[1])), Path(sys.argv[2]))
sys.exit(main(sys.argv[4:], installation=installation, replace=replace))
