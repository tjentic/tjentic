# Working on TJ Term

This file is the shared source of contributor instructions. Keep `CLAUDE.md` as a relative symlink to `AGENTS.md`.

Read the applicable pinned conventions before writing or reviewing code. When a change crosses languages, apply both sets. At configuration and API boundaries, check whether a field defines a closed domain choice. Parse those choices once and keep them typed inside the application. Read supported options for a specific model or host from its provider.

## Python

Use Python 3.12 or newer and manage dependencies with uv. Commit `uv.lock` when changing dependencies. Follow the pinned contributor standards for authored Python, including host adapters and scripts. The project uses their Ruff, mypy and pytest settings. [Python standards](https://github.com/tjdevkit/python-standards/tree/8a3bf5a435227cfbc681d20e4a0286e7d8d30887/standards)

Validate authored Python and the installed command from the checkout.

```sh
uv sync --locked
uv run --locked ruff format --check
uv run --locked ruff check
uv run --locked mypy
uv run --locked pytest
uv build --wheel
uv run --locked tj --version
uv tool run --isolated --python 3.12 \
  --from git+https://github.com/tjdevkit/python-standards.git@8a3bf5a435227cfbc681d20e4a0286e7d8d30887 \
  check-python-standards --root .
```

When a change affects a provider or a user's terminal, verify the wheel in a clean environment. Run the contributor checker from the TJ Term checkout so `--root .` checks the product's own sources. [Python standards checker](https://github.com/tjdevkit/python-standards/blob/8a3bf5a435227cfbc681d20e4a0286e7d8d30887/standards/tool/check-python-standards.md)

## Rust

For Rust changes, use the crate's pinned toolchain and its formatting, Clippy, and test gates. Read the relevant conventions before implementing or reviewing a crate. [Pinned Rust standards](https://github.com/tjdevkit/rust-standards/tree/05374eac81ce4bfffbe89fb71deaf12fcfdde2c3/standards)
