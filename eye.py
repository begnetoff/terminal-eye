#!/usr/bin/env python3
"""Compatibility launcher for the Rust EYE binary."""

import os
from pathlib import Path
import shutil
import subprocess
import sys


def release_binary():
    root = Path(__file__).resolve().parent
    binary = root / "target" / "release" / "eye"
    packaged = root / "dist" / "eye"
    for candidate in (binary, packaged):
        if os.access(candidate, os.X_OK):
            return candidate
    toolchain = root / ".toolchain"
    local_cargo = toolchain / "cargo" / "bin" / "cargo"
    environment = os.environ.copy()
    if local_cargo.is_file():
        cargo = local_cargo
        environment.update(
            RUSTUP_HOME=str(toolchain / "rustup"),
            CARGO_HOME=str(toolchain / "cargo"),
            PATH=f"{local_cargo.parent}{os.pathsep}{environment.get('PATH', '')}",
        )
    else:
        cargo = shutil.which("cargo")
        if cargo is None:
            raise RuntimeError("Отсутствует готовый бинарник и не найден cargo.")
    subprocess.run([cargo, "build", "--locked", "--release"], cwd=root, env=environment, check=True)
    return binary


if __name__ == "__main__":
    try:
        release = release_binary()
        arguments = sys.argv[1:]
        # The installed command is the convenient current-terminal preset;
        # invoking eye.py directly keeps the existing eye.conf defaults.
        if Path(sys.argv[0]).name == "eye" and "--config" not in arguments and not os.environ.get("EYE_CONFIG"):
            arguments = ["--profile", "abomination", "--detail", "ultra", *arguments]
        os.execv(release, [str(release), *arguments])
    except (OSError, RuntimeError, subprocess.CalledProcessError) as error:
        print(f"EYE: {error}", file=sys.stderr)
        raise SystemExit(1)
