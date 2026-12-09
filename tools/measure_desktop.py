#!/usr/bin/env python3
"""Sample real Kitty, EYE, broker and Hyprland processes without changing config."""

import argparse
import fcntl
import json
import os
from pathlib import Path
import re
import signal
import socket
import struct
import subprocess
import termios
import time

from measure import process_sample

ROOT = Path(__file__).resolve().parents[1]
HZ = os.sysconf("SC_CLK_TCK")


def hypr(command):
    return json.loads(subprocess.check_output(["hyprctl", "-j", command]))


def wait_at(call, seconds=5):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if v := call():
            return v
        time.sleep(.08)
    return None


def cursor_processes(binary):
    command = os.fsencode(binary)
    found = []
    for file in Path("/proc").glob("[0-9]*/cmdline"):
        try:
            argv = file.read_bytes().rstrip(b"\0").split(b"\0")
        except (OSError, PermissionError):
            continue
        if argv == [command, b"--broker"]:
            found.append(int(file.parent.name))
    return found


def sample(pids, seconds=5.0):
    now = time.monotonic()
    previous = {name: process_sample(pid) for name, pid in pids.items()}
    finish = now + seconds
    while time.monotonic() < finish:
        time.sleep(min(.22, max(0., finish - time.monotonic())))
    elapsed = time.monotonic() - now
    current = {name: process_sample(pid) for name, pid in pids.items()}
    return {
        name: {"cpu_pct_one_core": round((state[0] - previous[name][0]) * 100 / HZ / elapsed, 2),
               "rss_mib": round(state[1] / 1024, 2), "pss_mib": round(state[2] / 1024, 2)}
        for name, state in current.items()
    }


def child_size(pid):
    if pid is None:
        return None
    fd = os.open(f"/proc/{pid}/fd/0", os.O_RDONLY | os.O_NONBLOCK | os.O_NOCTTY)
    try:
        rows, cols, px, py = struct.unpack("HHHH", fcntl.ioctl(fd, termios.TIOCGWINSZ, bytes(8)))
        return {"grid": f"{cols}x{rows}", "content_pixels": f"{px}x{py}"}
    finally:
        os.close(fd)


def broker_snapshot(broker_pid, eye_pid):
    # Query the same private IPC as the app to confirm the measured visibility.
    base = Path(os.environ["XDG_RUNTIME_DIR"])
    for path in base.glob("eye-v1-*/socket"):
        try:
            with socket.socket(socket.AF_UNIX) as peer:
                peer.settimeout(1.2)
                peer.connect(os.fspath(path))
                peer.sendall(f"H {eye_pid} 0 0 0\n".encode())
                with peer.makefile("rb") as lines:
                    for line in lines:
                        parts = line.split()
                        if len(parts) == 14 and parts[0] == b"S" and parts[7] != b"-1" and int(parts[-1]) == broker_pid:
                            return {"visible": int(parts[7]), "cursor_queries": int(parts[11]),
                                    "geometry_queries": int(parts[12])}
        except OSError:
            continue
    return None


def one(index, name, command, compositor, font, binary, hide=False):
    app_class = f"eye-qa-{os.getpid()}-{index}"
    options = ["-o", "modify_font=cell_height -1px"] if name == "rust-extreme" else []
    helper = subprocess.Popen(["kitty", "--class", app_class, "-o", f"font_size={font}", *options, *command],
                              stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                              start_new_session=True)
    eye_pid = None
    try:
        find = lambda: next((w for w in hypr("clients") if w["class"] == app_class and w.get("mapped")), None)
        window = wait_at(find)
        assert window is not None, f"Kitty {name} was not mapped"
        if name != "blank-kitty":
            def tagged():
                w = find()
                if w and (m := re.search(r"(?:EYE:|· )(\d+)$", w["title"])):
                    return w, int(m[1])
                return None

            result = wait_at(tagged, 4)
            assert result, f"cannot identify EYE child for {name}"
            window, eye_pid = result
        if hide:
            address = window["address"]
            assert re.fullmatch("0x[0-9a-f]+", address)
            workspace = f"special:eye-qa-{os.getpid()}"
            expression = 'hl.dispatch(hl.dsp.window.move({window = "address:%s", workspace = "%s", follow = false}))' % (
                address, workspace,
            )
            moved = subprocess.check_output(["hyprctl", "eval", expression], text=True)
            if "error" in moved.lower():
                raise RuntimeError(moved)
            def concealed():
                w = find()
                if not w:
                    return None
                active = {m[o]["id"] for m in hypr("monitors") for o in ("activeWorkspace", "specialWorkspace")}
                return w if w["workspace"]["id"] not in active else None
            window = wait_at(concealed, 3)
            assert window, "unable to verify invisible Kitty"
        pids = {"kitty": helper.pid, "hyprland": compositor}
        if eye_pid:
            pids["eye"] = eye_pid
        if name.startswith("rust"):
            brokers = wait_at(lambda: cursor_processes(binary), 2)
            if brokers:
                assert len(brokers) == 1, brokers
                pids["broker"] = brokers[0]
        dimensions = child_size(eye_pid) or {}
        time.sleep(2.25)
        def snapshot():
            return broker_snapshot(pids["broker"], eye_pid)

        before = wait_at(snapshot, 5) if "broker" in pids else None
        result = sample(pids, seconds=6.0)
        after = wait_at(snapshot, 5) if "broker" in pids else None
        ipc_delta = {k: after[k] - before[k] for k in ("cursor_queries", "geometry_queries")} if after and before else None
        if hide:
            assert before and after and before["visible"] == 0 == after["visible"], (before, after)
            assert ipc_delta["cursor_queries"] == 0, ipc_delta
        return {"name": name, "font_pt": font, "visible": False if hide else window.get("visible"),
                "workspace": window["workspace"]["name"], "broker_queries": ipc_delta,
                "window_logical": window["size"], **dimensions, "processes": result}
    finally:
        if eye_pid is not None:
            try:
                os.kill(eye_pid, signal.SIGTERM)
            except ProcessLookupError:
                pass
        try:
            helper.wait(timeout=.6)
        except subprocess.TimeoutExpired:
            helper.terminate()
            try:
                helper.wait(timeout=.8)
            except subprocess.TimeoutExpired:
                helper.kill()
                helper.wait()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cxx", type=Path, default=Path("/tmp/eye-cxx-before"))
    parser.add_argument("--phase", action="append", choices=["blank-kitty", "cxx-visible", "rust-visible", "rust-hidden", "rust-extreme"])
    args = parser.parse_args()
    instances = hypr("instances")
    local = next(x for x in instances if x["instance"] == os.environ["HYPRLAND_INSTANCE_SIGNATURE"])
    compositor = local["pid"]
    binary = str(ROOT / "target/release/eye")
    if not args.phase:
        print(json.dumps({"name": "desktop-before", "processes": sample({"hyprland": compositor}, seconds=5)}), flush=True)
    phases = [
        ("blank-kitty", ["sleep", "20"], 4.0, False),
        ("cxx-visible", [str(args.cxx.resolve())], 4.0, False),
        ("rust-visible", [binary, "--seed", "8257"], 4.0, False),
        ("rust-hidden", [binary, "--seed", "8257"], 4.0, True),
        ("rust-extreme", [binary, "--seed", "8257", "--detail", "extreme", "--profile", "colony", "--spawn", "3"], 3.2, False),
    ]
    for i, (name, command, font, hide) in enumerate(phases):
        if args.phase and name not in args.phase:
            continue
        print(json.dumps(one(i, name, command, compositor, font, binary, hide)), flush=True)
        time.sleep(.28)
    wait_at(lambda: not cursor_processes(binary), 4)


if __name__ == "__main__":
    main()
