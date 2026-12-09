#!/usr/bin/env python3
"""Integration checks for the release binary on real Linux PTYs and local IPC."""

import fcntl
import json
import os
from pathlib import Path
import pty
import re
import select
import signal
import socket
import struct
import subprocess
import tempfile
import termios
import threading
import time

ROOT = Path(__file__).resolve().parents[1]
BINARY = ROOT / "target/release/eye"
BEGIN, END = b"\x1b[?2026h", b"\x1b[?2026l"
TOKEN = re.compile(r"\x1b\[([0-9;]*)([HJm])|([^\x1b])")


def wait_until(f, seconds=5):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if result := f():
            return result
        time.sleep(0.034)
    raise AssertionError("timed out")


class PTY:
    def __init__(self, env, *arguments):
        self.master, self.slave = pty.openpty()
        self.before = termios.tcgetattr(self.slave)
        self.resize(144, 64)
        self.process = subprocess.Popen([BINARY, *arguments], stdin=self.slave, stdout=self.slave,
                                        stderr=self.slave, env=env)
        self.pending = b""
        self.cells = {}
        self.row = self.col = 1
        self.rgb = (0, 0, 0)
        self.started = self.ended = False

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.close()

    def resize(self, cols, rows):
        fcntl.ioctl(self.slave, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, cols * 8, rows * 16))
        self.cols, self.rows = cols, rows

    def write(self, data):
        os.write(self.master, data)

    def consume(self, seconds, ascii_mode=True):
        until = time.monotonic() + seconds
        while (left := until - time.monotonic()) > 0 and select.select([self.master], [], [], left)[0]:
            self.pending += os.read(self.master, 65536)
            self.started |= b"\x1b[?1049h" in self.pending
            self.ended |= b"\x1b[?1049l" in self.pending
            while (a := self.pending.find(BEGIN)) >= 0:
                b = self.pending.find(END, a + len(BEGIN))
                if b < 0:
                    break
                raw = self.pending[a + len(BEGIN):b]
                self.pending = self.pending[b + len(END):]
                assert not ascii_mode or raw.isascii()
                assert b"\x1b]11;" not in raw and b"\x1b[48;2;" not in raw
                for match in TOKEN.finditer(raw.decode()):
                    setting, mode, glyph = match.groups()
                    if mode == "H":
                        self.row, self.col = map(int, setting.split(";")) if setting else (1, 1)
                    elif mode == "J":
                        self.cells.clear()
                    elif mode == "m" and setting.startswith("38;2;"):
                        self.rgb = tuple(map(int, setting.split(";")[2:]))
                    elif glyph and glyph not in "\r\n":
                        p = self.row, self.col
                        if glyph == " ":
                            self.cells.pop(p, None)
                        else:
                            self.cells[p] = glyph, self.rgb
                        self.col += 1
        return self

    def color_center(self):
        values = [col for (row, col), (_, (r, g, b)) in self.cells.items()
                  if 21 <= row <= 43 and r > 67 and r > 1.17 * g and r > 1.45 * b]
        assert len(values) > 12, len(values)
        return sum(values) / len(values)

    def line(self, row):
        return "".join(self.cells.get((row, x), (" ", None))[0] for x in range(1, self.cols + 1))

    def close(self):
        if self.process.poll() is None:
            self.process.terminate()
            try:
                self.process.wait(timeout=1)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait()
        os.close(self.master)
        os.close(self.slave)

    def restored(self):
        self.consume(.24)
        assert self.process.wait(timeout=2) == 0
        self.consume(.13)
        assert self.ended
        assert termios.tcgetattr(self.slave) == self.before


def functional(env):
    with PTY(env, "--seed", "8257", "--ascii", "--no-sync", "--archetype", "parasite") as term:
        term.consume(.33)
        assert term.started and len(term.cells) > 500
        term.write(b"\x1b[<35;12;32M")
        term.consume(.44)
        left = term.color_center()
        term.write(b"\x1b[<35;")
        term.consume(.024)
        term.write(b"130;33M")
        term.consume(.47)
        right = term.color_center()
        assert right - left > 17, (left, right)
        above = [(row, col) for (row, col), (_, rgb) in term.cells.items()
                 if row < 20 and col > 88 and max(rgb) >= 100]
        assert len(above) > 15
        row, col = sorted(above)[len(above) // 2]
        term.write(f"\x1b[<0;{col};{row}M".encode())
        term.consume(1.8)
        assert (row, col) not in term.cells or max(term.cells[row, col][1]) < 68
        term.write(b" dpf")
        term.consume(.21)
        term.resize(17, 7)
        term.consume(.70)
        assert "Resize terminal" in term.line(7)
        term.resize(144, 64)
        term.consume(.70)
        assert len(term.cells) > 150
        term.write(b"\x1b")
        term.restored()

    for sig in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP):
        with PTY(env, "--seed", "8257", "--ascii", "--no-sync") as term:
            assert term.consume(.13).started
            term.process.send_signal(sig)
            term.restored()


def detail_cycle(env):
    with PTY(env, "--seed","8257","--profile","abomination","--detail","low","--no-sync","--no-global-cursor","--events","0") as term:
        term.consume(.35,ascii_mode=False)
        assert "font control unavailable" in term.line(term.rows)
        for mode in ("balanced","high","extreme","ultra","low"):
            original=(term.cols,term.rows)
            term.write(b"D")
            term.consume(.45,ascii_mode=False)
            assert f"/ {mode}" in term.line(term.rows)
            assert "font unavailable" in term.line(term.rows)
            assert original==(term.cols,term.rows)
            glyphs=[glyph for (r,c),(glyph,_) in term.cells.items() if r<term.rows]
            dots=sum(0x2801<=ord(g)<=0x28ff for g in glyphs)
            if mode=="ultra":
                assert dots>100 and dots==len(glyphs)
            else:
                assert dots==0
        term.write(b"q")
        term.restored()

def connect(path, pid, sync=1, events=1):
    peer = socket.socket(socket.AF_UNIX)
    peer.settimeout(1.2)
    peer.connect(os.fspath(path))
    peer.sendall(f"H {pid} 0 {sync} {events}\n".encode())
    return peer


def read_matching(peer, match, duration=2.4):
    buffer = b""
    end = time.monotonic() + duration
    while time.monotonic() < end:
        if not select.select([peer], [], [], max(0., end - time.monotonic()))[0]:
            break
        data = peer.recv(8192)
        if not data:
            break
        buffer += data
        while b"\n" in buffer:
            line, buffer = buffer.split(b"\n", 1)
            if match(line):
                return line
    return None


def cluster(env):
    with tempfile.TemporaryDirectory(prefix="eye-ipc-qa-") as root:
        env = dict(env, XDG_RUNTIME_DIR=root)
        terms = []
        probes = []
        done = threading.Event()
        drainer = None
        try:
            for seed in range(10):
                terms.append(PTY(env, "--seed", str(seed), "--ascii", "--sync-events", "--no-global-cursor"))

            def drain_cluster():
                live = {term.master: term for term in terms}
                suffixes = {fd: b"" for fd in live}
                while live and not done.is_set():
                    for fd in select.select(list(live), [], [], .05)[0]:
                        try:
                            bytes_ = os.read(fd, 65536)
                            if not bytes_:
                                live.pop(fd)
                                continue
                        except OSError:
                            live.pop(fd)
                            continue
                        term = live[fd]
                        tail = suffixes[fd] + bytes_
                        term.started |= b"\x1b[?1049h" in tail
                        term.ended |= b"\x1b[?1049l" in tail
                        suffixes[fd] = tail[-12:]

            drainer = threading.Thread(target=drain_cluster, daemon=True)
            drainer.start()
            wait_until(lambda: all(t.started for t in terms))
            path = wait_until(lambda: next(Path(root).glob("eye-v1-*/socket"), None))
            a = connect(path, 400001)
            b = connect(path, 400002)
            no_sync = connect(path, 400003, sync=0)
            probes.extend([a, b, no_sync])
            full = read_matching(a, lambda s: s.startswith(b"S ") and int(s.split()[10]) == 11)
            assert full, "ten apps and one other probe must share one broker"
            pid = int(full.split()[-1])
            a.sendall(b"P stare\n")
            assert read_matching(b, lambda s: s == b"P stare")
            assert not read_matching(no_sync, lambda s: s.startswith(b"P "), .26)
            a.sendall(b"P blink\n")
            assert read_matching(b, lambda s: s == b"P blink")
            # A terminated broker should be replaced by the very same set of clients.
            os.kill(pid, signal.SIGTERM)
            for peer in probes:
                peer.close()
            probes.clear()
            def restarted():
                try:
                    with connect(path, 400004) as peer:
                        line = read_matching(peer, lambda s: s.startswith(b"S "), .4)
                        if line and int(line.split()[-1]) != pid:
                            return int(line.split()[-1])
                except OSError:
                    pass
                return None

            second = wait_until(restarted, 5.0)
            for t in terms:
                t.write(b"q")
            for t in terms:
                assert t.process.wait(timeout=2) == 0
                assert termios.tcgetattr(t.slave) == t.before
            wait_until(lambda: all(t.ended for t in terms))
            wait_until(lambda: not path.exists(), 4.5)
            return {"clients": len(terms), "first_broker": pid, "replacement_broker": second,
                    "opt_in_event_and_blink": True, "solo_peer_isolated": True, "socket_removed": True}
        finally:
            done.set()
            if drainer:
                drainer.join(timeout=1)
            for peer in probes:
                peer.close()
            for t in terms:
                t.close()


if __name__ == "__main__":
    environment = dict(os.environ, TERM="xterm-kitty")
    for name in ("HYPRLAND_INSTANCE_SIGNATURE", "KITTY_WINDOW_ID"):
        environment.pop(name, None)
    functional(environment)
    detail_cycle(environment)
    print(json.dumps({"pty": "follow, close, ASCII, transparency, all 5 levels, microdot, safe font fallback, hotkeys, resize, Escape, SIGINT, SIGTERM, SIGHUP",
                      "cluster": cluster(environment)}))
