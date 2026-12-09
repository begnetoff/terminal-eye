#!/usr/bin/env python3
"""Build the native terminal eye once, then replace this process with it."""

import fcntl
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


def executable():
    source = Path(__file__).resolve().with_name("eye.cpp")
    flags = ("-std=c++20", "-O3", "-DNDEBUG", "-s")
    build_id = hashlib.blake2s(
        source.read_bytes() + " ".join((os.uname().machine, *flags)).encode(),
        digest_size=12,
    ).hexdigest()
    cache = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache")
    target = cache / "terminal-eye" / build_id / "eye"
    if os.access(target, os.X_OK):
        return target

    target.parent.mkdir(parents=True, exist_ok=True)
    with (target.parent / "build.lock").open("a") as lock:
        fcntl.flock(lock.fileno(), fcntl.LOCK_EX)
        if os.access(target, os.X_OK):
            return target
        compiler = shutil.which("c++")
        if compiler is None:
            raise RuntimeError("Для первого запуска нужен компилятор C++20 (команда c++).")
        with tempfile.TemporaryDirectory(dir=target.parent) as temporary:
            binary = Path(temporary) / "eye"
            subprocess.run([compiler, *flags, str(source), "-o", str(binary)], check=True)
            os.replace(binary, target)
    return target


def main():
    try:
        program = executable()
        if sys.argv[1:] == ["--window"]:
            kitty = shutil.which("kitty")
            if kitty is None:
                raise RuntimeError("Для --window нужен терминал Kitty.")
            os.execv(kitty, [kitty, "--class", "ascii-eye", "-o", "font_size=6.0", str(program)])
        os.execv(program, [str(program), *sys.argv[1:]])
    except (OSError, RuntimeError, subprocess.CalledProcessError) as error:
        print(f"Не удалось запустить глаз. {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
