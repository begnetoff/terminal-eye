#!/usr/bin/env python3
"""Measure terminal applications on identical, drained Linux PTYs."""

import argparse
import fcntl
import json
import os
from pathlib import Path
import pty
import selectors
import statistics
import struct
import subprocess
import termios
import time

FRAME = b"\x1b[?2026h"


def process_sample(pid):
    root = Path("/proc") / str(pid)
    stat = (root / "stat").read_text().rsplit(")", 1)[1].split()
    status = (root / "status").read_text().splitlines()
    rss = int(next(line for line in status if line.startswith("VmRSS:")).split()[1])
    pss = next(line for line in (root / "smaps_rollup").read_text().splitlines() if line.startswith("Pss:"))
    return int(stat[11]) + int(stat[12]), rss, int(pss.split()[1])


def measure(command, count, rows, cols, duration, warmup, moving, keep_hyprland=False, commands=None):
    children = []
    env = dict(os.environ)
    if not keep_hyprland:
        for key in ("HYPRLAND_INSTANCE_SIGNATURE", "KITTY_WINDOW_ID"):
            env.pop(key, None)
        env["TERM"] = "xterm-kitty"
    with selectors.DefaultSelector() as mux:
        try:
            for index in range(count):
                master, slave = pty.openpty()
                fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, cols * 8, rows * 16))
                child = subprocess.Popen(commands[index] if commands else command, stdin=slave, stdout=slave, stderr=slave, env=env)
                os.close(slave)
                os.set_blocking(master, False)
                mux.register(master, selectors.EVENT_READ, index)
                children.append((master, child))

            frames = [0] * count
            volume = 0
            tails = [b""] * count
            launch = time.monotonic()
            first = [None] * count
            counters = []
            resident = []

            def pump(seconds, motion=False, profiling=False):
                nonlocal volume
                start = time.monotonic()
                next_input = start
                next_sample = start + 0.35
                sequence = 0
                while (now := time.monotonic()) - start < seconds:
                    if motion and now >= next_input:
                        x = 9 + sequence * 3 % (cols - 16)
                        y = 4 + sequence * 2 % (rows - 8)
                        os.write(children[0][0], f"\x1b[<35;{x};{y}M".encode())
                        next_input, sequence = now + 1 / 24, sequence + 1
                    if profiling and now >= next_sample:
                        snapshot = [process_sample(child.pid) for _, child in children]
                        counters.append((now, sum(item[0] for item in snapshot)))
                        resident.append(statistics.median(item[1] for item in snapshot))
                        next_sample = now + 0.35
                    for key, _ in mux.select(0.015):
                        try:
                            data = os.read(key.fd, 65536)
                        except BlockingIOError:
                            continue
                        index = key.data
                        total = tails[index] + data
                        updates = total.count(FRAME)
                        if updates and first[index] is None:
                            first[index] = time.monotonic() - launch
                        frames[index] += updates
                        tails[index] = total[-(len(FRAME) - 1):]
                        volume += len(data)
                return time.monotonic() - start

            pump(0.35)
            for fd, _ in children[1:]:
                os.write(fd, b"\x1b[O")
            pump(max(warmup - 0.35, 0))
            hz = os.sysconf("SC_CLK_TCK")
            before_time = time.monotonic()
            before = [process_sample(child.pid) for _, child in children]
            counters.append((before_time, sum(sample[0] for sample in before)))
            frames[:] = [0] * count
            volume = 0
            elapsed = pump(duration, motion=moving, profiling=True)
            seconds = time.monotonic()
            after = [process_sample(child.pid) for _, child in children]
            counters.append((seconds, sum(sample[0] for sample in after)))
            peaks = [
                (latter[1] - former[1]) / hz / (latter[0] - former[0]) * 100
                for former, latter in zip(counters, counters[1:])
                if latter[0] - former[0] >= 0.2
            ]
            return {
                "command": command if commands is None else commands,
                "instances": count,
                "size": f"{cols}x{rows}",
                "moving_first": moving,
                "warmup_s": warmup,
                "seconds": round(elapsed, 2),
                "sum_cpu_pct_one_core": round(sum(b[0] - a[0] for a, b in zip(before, after)) / hz / elapsed * 100, 2),
                "peak_cpu_pct_350ms": round(max(peaks, default=0.0), 2),
                "median_rss_mib": round(statistics.median(sample[1] for sample in after) / 1024, 2),
                "initial_rss_mib": round(statistics.median(sample[1] for sample in before) / 1024, 2),
                "peak_rss_mib": round(max(resident, default=max(sample[1] for sample in after)) / 1024, 2),
                "median_pss_mib": round(statistics.median(sample[2] for sample in after) / 1024, 2),
                "output_kib_s": round(volume / elapsed / 1024, 2),
                "emitted_fps_first": round(frames[0] / elapsed, 2),
                "first_frame_ms": round(statistics.median([t for t in first if t is not None]) * 1000, 1),
            }
        finally:
            for fd, child in children:
                try:
                    os.write(fd, b"q")
                    child.wait(timeout=0.35)
                except (OSError, subprocess.TimeoutExpired):
                    child.terminate()
                    try:
                        child.wait(timeout=0.35)
                    except subprocess.TimeoutExpired:
                        child.kill()
                        child.wait()
                os.close(fd)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--count", type=int, default=1)
    parser.add_argument("--rows", type=int, default=36)
    parser.add_argument("--cols", type=int, default=112)
    parser.add_argument("--seconds", type=float, default=6)
    parser.add_argument("--warmup", type=float, default=1)
    parser.add_argument("--move", action="store_true")
    parser.add_argument("--hyprland", action="store_true")
    parser.add_argument("command", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    command = args.command[1:] if args.command[:1] == ["--"] else args.command
    if not command or args.count < 1 or min(args.rows, args.cols) < 10:
        parser.error("provide a command and a valid PTY size and count")
    print(json.dumps(measure(command, args.count, args.rows, args.cols, args.seconds, args.warmup, args.move, args.hyprland)))
