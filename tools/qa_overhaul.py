#!/usr/bin/env python3
"""Real Kitty/Hyprland tests. Only launches and closes its own windows; no config writes.
A temporary workspace is used for screenshots and visible multi-window tests.
"""
import argparse
import base64
import fcntl
import hashlib
import json
import os
from pathlib import Path
import signal
import socket
import struct
import subprocess as sp
import tempfile
import termios
import time
from contextlib import contextmanager
from measure import process_sample
from measure_desktop import cursor_processes, broker_snapshot

ROOT = Path(__file__).resolve().parents[1]
BINARY = ROOT / "target/release/eye"
MODES = ["low", "balanced", "high", "extreme", "ultra"]
POINTS = dict(zip(MODES, [10, 7, 5, 4, 4]))
HZ = os.sysconf("SC_CLK_TCK")

def hy(command):
    return json.loads(sp.check_output(["hyprctl", "-j", command]))

def focus(workspace):
    sp.run(["hyprctl", "eval", 'hl.dispatch(hl.dsp.focus({workspace = "%s"}))' % workspace],
           stdout=sp.DEVNULL, check=True)

def wait_for(fn, seconds=8.0):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        q = fn()
        if q:
            return q
        time.sleep(.06)
    raise RuntimeError("timed out")

@contextmanager
def temporary_workspace():
    old = hy("activeworkspace")["id"]
    used = {w["id"] for w in hy("workspaces")}
    new = next(i for i in range(97, 65, -1) if i not in used)
    focus(new)
    wait_for(lambda: hy("activeworkspace")["id"] == new)
    try:
        yield new
    finally:
        if hy("activeworkspace")["id"] == new:
            focus(old)

def config_hashes():
    home = Path.home()
    paths = [home / ".config/kitty/kitty.conf",
             home / ".local/state/omarchy/current/theme/kitty.conf"]
    paths.extend(p for p in (home / ".config/hypr").rglob("*") if p.is_file() and not p.is_symlink())
    return {str(p): hashlib.sha256(p.read_bytes()).hexdigest() for p in paths if p.is_file()}

class EyeWindow:
    def __init__(self, mode, directory, index=0, extra=()):
        self.mode = mode
        self.metrics = directory / f"eye-{index}.json"
        self.proc = sp.Popen([str(ROOT / "eye.py"), "--window", "--profile", "abomination",
                              "--detail", mode, "--seed", str(8257 + index), "--metrics",
                              str(self.metrics), *extra], stdout=sp.DEVNULL, stderr=sp.DEVNULL)
        self.path = Path(os.environ["XDG_RUNTIME_DIR"]) / f"eye-kitty-{self.proc.pid}.sock"
        self.fd = None
        self.pid = self.wid = None

    def connect(self):
        wait_for(lambda: self.path.exists())
        def window():
            try:
                tree = json.loads(self.cli("ls"))
                return tree[0]["tabs"][0]["windows"][0]
            except (ValueError, IndexError, sp.CalledProcessError):
                return None
        win = wait_for(window)
        self.pid, self.wid = win["pid"], win["id"]
        self.fd = os.open(f"/proc/{self.pid}/fd/0", os.O_RDONLY | os.O_NONBLOCK | os.O_NOCTTY)
        wait_for(self.window)
        return self

    def cli(self, *args):
        return sp.check_output(["kitten", "@", "--to", f"unix:{self.path}", *args], stderr=sp.DEVNULL)

    def send(self, data):
        request = {"cmd":"send-text", "version":[0,26,0], "no_response":True,
                   "payload":{"match":f"id:{self.wid}", "data":"base64:"+base64.b64encode(data).decode(),
                              "bracketed_paste":"disable"}}
        with socket.socket(socket.AF_UNIX) as s:
            s.settimeout(.5)
            s.connect(str(self.path))
            s.sendall(b"\x1bP@kitty-cmd"+json.dumps(request).encode()+b"\x1b\\")

    def text(self):
        return self.cli("get-text", "--match", f"id:{self.wid}").decode()

    def grid(self):
        rows, cols, px, py = struct.unpack("HHHH", fcntl.ioctl(self.fd, termios.TIOCGWINSZ, bytes(8)))
        return {"cols":cols,"rows":rows,"content_pixels":[px,py],
                "cell_pixels":[round(px/cols,3),round(py/rows,3)] if cols and rows else [0,0]}

    def window(self):
        return next((w for w in hy("clients") if w["pid"] == self.proc.pid and w["mapped"]), None)

    def screenshot(self, path):
        w = self.window()
        x,y = w["at"]
        width,height = w["size"]
        border = 2
        sp.run(["grim","-g",f"{x-border},{y-border} {width+2*border}x{height+2*border}",str(path)],check=True)
        return w["size"]

    def close(self):
        if self.proc.poll() is None:
            if self.wid is not None:
                try:self.send(b"q")
                except OSError:pass
            try:
                self.proc.wait(timeout=2)
            except sp.TimeoutExpired:
                self.proc.terminate()
                try: self.proc.wait(timeout=1.5)
                except sp.TimeoutExpired:
                    self.proc.kill()
                    self.proc.wait()
        if self.fd is not None:
            os.close(self.fd)
            self.fd = None
        if self.pid and Path(f"/proc/{self.pid}").exists():
            # Only our tracked EYE child, if Kitty unexpectedly terminated first.
            try:
                if Path(f"/proc/{self.pid}/exe").resolve() == BINARY: os.kill(self.pid,signal.SIGTERM)
            except (OSError,ProcessLookupError): pass
        return json.loads(self.metrics.read_text()) if self.metrics.is_file() else None

def visual(outdir):
    outdir.mkdir(parents=True,exist_ok=True)
    data = []
    with temporary_workspace(), tempfile.TemporaryDirectory() as tmp:
        wins=[]
        try:
            # A separate EYE is the isolation sentinel and keeps a reproducible tile geometry.
            for i,mode in enumerate(["low","balanced"]):
                w=EyeWindow(mode,Path(tmp),i,("--no-global-cursor","--no-sync","--events","0","--spawn","180"))
                wins.append(w)
                w.connect()
            eye, sentinel=wins
            address=eye.window()["address"]
            sp.run(["hyprctl","eval",f'hl.dispatch(hl.dsp.focus({{window = "address:{address}"}}))'],stdout=sp.DEVNULL,check=True)
            time.sleep(1.15)
            eye.send(b"f")
            time.sleep(.4)
            fixed = sentinel.grid()
            size = eye.window()["size"]
            for i,mode in enumerate(MODES):
                if i:
                    eye.send(b"D")
                    text = wait_for(lambda: (t if f"/ {mode}" in (t := eye.text()) else None), 3)
                    assert "font control failed" not in text, text[-300:]
                time.sleep(3.12 if i else .3)
                assert eye.window()["size"]==size
                assert sentinel.grid()==fixed, "unrelated Kitty changed size"
                raw=eye.text()
                grid=eye.grid()
                braided=sum(0x2801<=ord(c)<=0x28ff for c in raw)
                nonspace=sum(not c.isspace() for c in raw)
                assert (braided>100 and braided==nonspace) if mode=="ultra" else braided==0, (mode, braided, nonspace)
                path=outdir/f"{mode}.png"
                eye.screenshot(path)
                data.append({"mode":mode,"font_pt":POINTS[mode],**grid,"logical_window":size,
                             "visible_symbols":nonspace,"braille_symbols":braided,"unchanged_sentinel_grid":fixed})
                print(json.dumps(data[-1]),flush=True)
            eye.send(b"D")
            wait_for(lambda: "/ low" in eye.text(),3)
            assert eye.grid()=={k:data[0][k] for k in ("cols","rows","content_pixels","cell_pixels")}
            # Independent renderer and manual font hotkeys.
            eye.send(b"r")
            wait_for(lambda: any(0x2801<=ord(c)<=0x28ff for c in eye.text()),3)
            eye.send(b"r")
            wait_for(lambda: not any(0x2801<=ord(c)<=0x28ff for c in eye.text()),3)
            eye.send(b"-")
            wait_for(lambda: eye.grid()["cols"]>data[0]["cols"],3)
            eye.send(b"+")
            wait_for(lambda: eye.grid()["cols"]==data[0]["cols"],3)
            assert sentinel.grid()==fixed
            assert all(w.proc.poll() is None for w in wins)
        finally:
            for w in wins:w.close()
        wait_for(lambda:all(not w.path.exists() for w in wins))
    return data

def sample_group(name, modes, seconds=6, moving=True, extra=(), hidden=False):
    with temporary_workspace() as workspace, tempfile.TemporaryDirectory() as tmp:
        windows=[]
        try:
            for i,mode in enumerate(modes):
                w=EyeWindow(mode,Path(tmp),i,extra)
                windows.append(w)
            for w in windows: w.connect()
            address=windows[0].window()["address"]
            sp.run(["hyprctl","eval",f'hl.dispatch(hl.dsp.focus({{window = "address:{address}"}}))'],stdout=sp.DEVNULL,check=True)
            time.sleep(.9)
            comp=next(x["pid"] for x in hy("instances") if x["instance"]==os.environ["HYPRLAND_INSTANCE_SIGNATURE"])
            brokers=wait_for(lambda:cursor_processes(str(BINARY)))
            assert len(brokers)==1,brokers
            pids={"hyprland":comp,"broker":brokers[0]}
            pids.update({f"eye-{i}":w.pid for i,w in enumerate(windows)})
            pids.update({f"kitty-{i}":w.proc.pid for i,w in enumerate(windows)})
            steps=0
            if hidden:
                # Only switch workspace; no window rules, no system configuration changes.
                used={w["id"] for w in hy("workspaces")}
                blank=next(i for i in range(64,50,-1) if i not in used)
                focus(blank)
                time.sleep(.75)
            snap1=broker_snapshot(brokers[0],windows[0].pid)
            begin = {key:process_sample(pid) for key,pid in pids.items()}
            start=time.monotonic()
            while (t:=time.monotonic()-start)<seconds:
                if moving and not hidden:
                    window=windows[0]
                    d=window.grid()
                    col=max(1,round(d["cols"]*(0.1+0.8*(steps%23)/22)))
                    row=max(1,round(d["rows"]*(0.23+0.53*((steps*7)%19)/18)))
                    window.send(f"\x1b[<35;{col};{row}M".encode())
                steps+=1
                time.sleep(.05 if moving else .18)
            elapsed=time.monotonic()-start
            end={key:process_sample(pid) for key,pid in pids.items()}
            snap2=broker_snapshot(brokers[0],windows[0].pid)
            if hidden: focus(workspace)
            grids=[w.grid() for w in windows]
            processes={key:{"cpu_pct_one_core":round((v[0]-begin[key][0])*100/HZ/elapsed,2),
                            "rss_mib":round(v[1]/1024,2),"pss_mib":round(v[2]/1024,2)} for key,v in end.items()}
            row={"name":name,"modes":modes,"seconds":round(elapsed,2),"moving_first":moving,"hidden":hidden,
                 "grids":grids,"processes":processes,
                 "broker_queries":{k:snap2[k]-snap1[k] for k in ("cursor_queries","geometry_queries")} if snap1 and snap2 else None,
                 "broker_visible":snap2["visible"] if snap2 else None}
        finally:
            if hidden and hy("activeworkspace")["id"]!=workspace: focus(workspace)
            metrics=[]
            # Exit all first so teardown does not cause staggered CPU measurements.
            for w in windows:
                try:w.send(b"q")
                except OSError:pass
            for w in windows:metrics.append(w.close())
            wait_for(lambda:all(not w.path.exists() for w in windows))
        row["live_metrics"]=metrics
        row["sockets_removed"]=True
        return row

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("phase",choices=["visual","singles","groups","rest"])
    parser.add_argument("--out",type=Path,default=ROOT/"measurements")
    args=parser.parse_args()
    args.out.mkdir(parents=True,exist_ok=True)
    before=config_hashes()
    if args.phase=="visual":
        rows=visual(ROOT/"examples"/"overhaul")
        (args.out/"overhaul-visual.json").write_text(json.dumps(rows,indent=2))
    else:
        if args.phase=="singles":cases=[(f"one-{mode}",[mode],6,True,(),False) for mode in MODES]
        elif args.phase=="groups":
            cases=[("five-ultra",["ultra"]*5,7,True,(),False),
                   ("ten-mixed",MODES*2,7,True,(),False),
                   ("ten-ultra",["ultra"]*10,7,True,(),False)]
        else:
            cases=[("ultra-idle",["ultra"],10,False,(),False),
                   ("ultra-hidden",["ultra"],7,False,(),True),
                   ("ultra-organism",["ultra"],13,True,("--event","organism","--spawn","2"),False)]
        path=args.out/f"overhaul-{args.phase}.jsonl"
        with path.open("w") as out:
            for name,modes,seconds,moving,extra,hidden in cases:
                result=sample_group(name,modes,seconds,moving,extra,hidden)
                line=json.dumps(result)
                out.write(line+"\n");out.flush()
                print(line,flush=True)
    assert before==config_hashes(), "User config files unexpectedly changed"
    wait_for(lambda: not cursor_processes(str(BINARY)),5)
    print("User config hashes unchanged; no test sockets or broker remain.",flush=True)

if __name__=="__main__":
    main()
