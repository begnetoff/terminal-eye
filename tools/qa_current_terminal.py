#!/usr/bin/env python3
"""Exercise installed 'eye' inside a normal Omarchy Kitty shell, never a new EYE window."""
import os
from pathlib import Path
import subprocess as sp
import time
import json
from qa_overhaul import EyeWindow, temporary_workspace, wait_for, config_hashes, hy

def main():
    before = config_hashes()
    checks = {}
    with temporary_workspace():
        p = sp.Popen(["kitty", "--class", "eye-qa-current", "-o", "font_size=9.0",
                      "bash", "--noprofile", "--norc", "-i"],
                     stdout=sp.DEVNULL, stderr=sp.DEVNULL)
        w = EyeWindow.__new__(EyeWindow)
        w.proc, w.path = p, Path(os.environ["XDG_RUNTIME_DIR"])/f"omarchy-kitty-{p.pid}"
        w.fd = w.pid = w.wid = None
        try:
            w.connect()
            time.sleep(.3)
            # Test a manual zoom different from the configured default, not merely a reset.
            w.cli("action", "--match", f"id:{w.wid}", "change_font_size current 11.5")
            time.sleep(.25)
            old = w.grid()
            # Bash may echo the command; match a complete result line instead.
            def quote_font(tag):
                w.send(f"printf '{tag}:'; kitten query-terminal font_size\n".encode())
                wait_for(lambda: any(line.strip()==f"{tag}:font_size: 11.5" for line in w.text().splitlines()),5)
            quote_font("BEFORE")
            checks["original"] = old
            w.send(b"eye\n")
            wait_for(lambda:w.grid()["cols"]>old["cols"]*1.5,5)
            wait_for(lambda:any(0x2801<=ord(c)<=0x28ff for c in w.text()),5)
            checks["ultra"] = w.grid()
            assert len([x for x in hy("clients") if x["class"]=="eye-qa-current"])==1
            for mode in ("low","balanced","high","extreme","ultra"):
                w.send(b"D")
                wait_for(lambda:f"/ {mode}" in w.text(),5)
                checks[mode]=w.grid()
            w.send(b"q")
            wait_for(lambda:w.grid()==old,5)
            quote_font("AFTER_Q")
            checks["q_exact_zoom_restored"]=True
            w.send(b"eye --no-sync --no-global-cursor\n")
            wait_for(lambda:w.grid()["cols"]>old["cols"]*1.5,5)
            w.send(b"\x03")
            wait_for(lambda:w.grid()==old,5)
            quote_font("AFTER_CTRL_C")
            checks["ctrl_c_exact_zoom_restored"]=True
            w.send(b"eye --keep-font --no-sync --no-global-cursor\n")
            wait_for(lambda:any(0x2801<=ord(c)<=0x28ff for c in w.text()),5)
            assert w.grid()==old
            w.send(b"q")
            wait_for(lambda:not any(0x2801<=ord(c)<=0x28ff for c in w.text()),5)
            quote_font("AFTER_KEEP_FONT")
            checks["keep_font"]=True
            w.send(b"eye --no-sync --no-global-cursor\n")
            wait_for(lambda:w.grid()["cols"]>old["cols"]*1.5,5)
            w.send(b"\x1a")
            wait_for(lambda:w.grid()==old,5)
            wait_for(lambda:"Stopped" in w.text(),5)
            w.send(b"fg\n")
            wait_for(lambda:w.grid()["cols"]>old["cols"]*1.5,5)
            w.send(b"q")
            wait_for(lambda:w.grid()==old,5)
            quote_font("AFTER_SUSPEND")
            checks["suspend_resume"]=True
            # A top-level OS window containing multiple tabs shares a single font;
            # EYE must not change it when that would resize unrelated panes.
            other = int(w.cli("launch","--type=tab","--dont-take-focus","--title=QA-sentinel","bash","--noprofile","--norc","-i"))
            time.sleep(.3)
            shared=w.grid()
            w.send(b"eye --no-sync --no-global-cursor\n")
            wait_for(lambda:"font control unavailable" in w.text(),5)
            assert w.grid()==shared
            w.send(b"q")
            wait_for(lambda:not any(0x2801<=ord(c)<=0x28ff for c in w.text()),5)
            assert w.grid()==shared
            w.cli("close-window","--match",f"id:{other}")
            checks["shared_tabs_font_unchanged"]=True
            checks["one_os_window"]=True
        finally:
            if p.poll() is None:
                try:w.cli("close-window","--match","all")
                except (OSError,sp.CalledProcessError):pass
                try:p.wait(timeout=2)
                except sp.TimeoutExpired:
                    p.terminate()
                    p.wait(timeout=5)
            if w.fd is not None:os.close(w.fd)
            wait_for(lambda:not w.path.exists(),4)
    assert before==config_hashes()
    checks["user_configs_unchanged"]=True
    print(json.dumps(checks,ensure_ascii=False,indent=2))

if __name__=="__main__":main()
