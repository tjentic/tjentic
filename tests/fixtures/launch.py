"""Run `tj` against a fake install and record where it would replace itself."""

import json
import sys
from functools import partial
from importlib.metadata import PathDistribution
from pathlib import Path
from typing import NoReturn

from tjentic import cli
from tjentic.update import Installation


def replace(output: Path, program: str, argv: list[str]) -> NoReturn:
    output.write_text(json.dumps([program, argv]), encoding="utf-8")
    sys.exit(0)


def main() -> None:
    installation = Installation.read(
        PathDistribution(Path(sys.argv[1])), Path(sys.argv[2])
    )
    sys.exit(
        cli.main(
            sys.argv[4:],
            installation=installation,
            replace=partial(replace, Path(sys.argv[3])),
        )
    )


if __name__ == "__main__":
    main()
