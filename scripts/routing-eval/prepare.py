"""Create one disposable routing project and print its source prompt."""

import argparse
import subprocess
import tomllib
from pathlib import Path


def main() -> None:
    with Path(__file__).with_name("cases.toml").open("rb") as stream:
        spec = tomllib.load(stream)
    recipients = {"claude": "Codex", "codex": "Claude"}
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="new project directory")
    parser.add_argument("source", choices=recipients)
    parser.add_argument("case", choices=spec["cases"])
    args = parser.parse_args()
    prompt = spec["cases"][args.case]["prompt"].format(
        recipient=recipients[args.source]
    )
    args.directory.mkdir()
    for name, content in spec["files"].items():
        (args.directory / name).write_text(content, encoding="utf-8")
    subprocess.run(["git", "init", "--quiet", str(args.directory)], check=True)
    print(prompt)


if __name__ == "__main__":
    main()
