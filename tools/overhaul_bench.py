#!/usr/bin/env python3
"""Identical 173×95 Linux PTYs, differential output drained. No desktop windows."""
import json
from pathlib import Path
from measure import measure
ROOT=Path(__file__).resolve().parents[1]
BIN=str(ROOT/"target/release/eye")
OUT=ROOT/"measurements"
def command(mode,*extra):
    return [BIN,"--profile","abomination","--detail",mode,"--seed","8257","--no-sync","--no-global-cursor",*extra]

def main():
    modes=["low","balanced","high","extreme","ultra"]
    cases=[
        ("one-ultra-pty",1,6.,1.5,True,command("ultra"),None),
        ("five-ultra-pty",5,7.,1.5,True,command("ultra"),None),
        ("ten-mixed-pty",10,7.,1.5,True,command("ultra"),[command(m) for m in modes*2]),
        ("ten-ultra-pty",10,7.,1.5,True,command("ultra"),None),
        ("dormant-ultra-pty",1,10.,64.,False,command("ultra","--events","0","--spawn","180"),None),
        ("soak-ultra-pty",1,120.,1.5,True,command("ultra","--event","false-darkness","--eyes","16","--spawn","2","--metrics",str(OUT/"overhaul-soak-live.json")),None),
    ]
    with (OUT/"overhaul-pty.jsonl").open("w") as result:
        for name,n,seconds,warmup,moving,cmd,commands in cases:
            data=measure(cmd,n,95,173,seconds,warmup,moving,commands=commands)
            data["name"]=name
            line=json.dumps(data)
            result.write(line+"\n")
            result.flush()
            print(line,flush=True)
if __name__=="__main__":main()
