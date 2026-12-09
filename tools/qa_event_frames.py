#!/usr/bin/env python3
"""Inspect every new event in a real Kitty using deterministic ANSI captures.
No image protocol is used: playback prints the binary's actual ANSI characters.
"""
import os
from pathlib import Path
import json
import shutil
import subprocess as sp
import sys
import tempfile
import time
from PIL import Image,ImageDraw,ImageFont
from qa_overhaul import EyeWindow, temporary_workspace, wait_for, config_hashes
from overhaul_previews import EVENTS,FONT

ROOT=Path(__file__).resolve().parents[1]
OUT=ROOT/"examples/overhaul"

def playback(directory):
    import termios,tty
    term=termios.tcgetattr(0)
    tty.setraw(0)
    try:
        os.write(1,b"\x1b[?1049h\x1b[?25l")
        for i in range(len(EVENTS)):
            while True:
                key=os.read(0,1)
                if key==b"q" or not key:return
                if key==b"n":break
            payload=b"\x1b[?2026h"+(directory/f"{i}.ans").read_bytes()+b"\x1b[?2026l"
            remaining=memoryview(payload)
            while remaining:remaining=remaining[os.write(1,remaining):]
            (directory/f"{i}.ready").touch()
        while (key:=os.read(0,1)) and key!=b"q":pass
    finally:
        os.write(1,b"\x1b[0m\x1b[?25h\x1b[?1049l")
        termios.tcsetattr(0,termios.TCSANOW,term)

def test():
    before=config_hashes()
    OUT.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        root=Path(td)
        # Generate reproducible frames before disturbing the active desktop.
        for i,(name,seconds) in enumerate(EVENTS):
            sp.run([str(ROOT/"target/release/eye"),"--profile","abomination","--detail","ultra",
                    "--size","173x95","--seed","8257","--events","0","--spawn","3",
                    "--event",name,"--at",str(seconds),"--capture",str(root/f"{i}.ans")],check=True)
        with temporary_workspace():
            lead=None
            sentinel=None
            try:
                addr=Path(os.environ["XDG_RUNTIME_DIR"])/f"eye-qa-event-{os.getpid()}.sock"
                proc=sp.Popen(["kitty","--class","ascii-eye","-o","font_size=4",
                               "-o","allow_remote_control=socket-only","--listen-on",f"unix:{addr}",
                               "-o","symbol_map=U+2800-U+28FF JetBrainsMono Nerd Font",
                               sys.executable,str(Path(__file__).resolve()),"--play",str(root)],
                              stdout=sp.DEVNULL,stderr=sp.DEVNULL)
                # Reuse the test wrapper only for the owned process and PTY/screenshot helpers.
                lead=EyeWindow.__new__(EyeWindow)
                lead.proc=proc
                lead.path=addr
                lead.pid=lead.wid=lead.fd=None
                lead.metrics=root/"unused.json"
                lead.connect()
                sentinel=EyeWindow("low",root,42,("--no-global-cursor","--no-sync","--events","0")).connect()
                time.sleep(.45)
                address=lead.window()["address"]
                sp.run(["hyprctl","eval",f'hl.dispatch(hl.dsp.focus({{window = "address:{address}"}}))'],stdout=sp.DEVNULL,check=True)
                time.sleep(.25)
                g=lead.grid()
                assert (g["cols"],g["rows"])==(173,95),g
                meta=[]
                for i,(name,seconds) in enumerate(EVENTS):
                    lead.send(b"n")
                    wait_for(lambda:(root/f"{i}.ready").exists(),3)
                    time.sleep(.22)
                    text=lead.text()
                    glyphs=[c for c in text if not c.isspace()]
                    assert glyphs and all(0x2801<=ord(c)<=0x28ff for c in glyphs),name
                    lead.screenshot(root/f"{i}.png")
                    if name in {"horizon","deep-pupil","false-darkness","anatomical-paradox","pupil-fracture","organism"}:
                        shutil.copyfile(root/f"{i}.png",OUT/f"event-{name}.png")
                    meta.append({"event":name,"seconds":seconds,"seed":8257,"braille_cells":len(glyphs),**g})
                lead.send(b"q")
                try:lead.proc.wait(timeout=1)
                except sp.TimeoutExpired:pass # cleanup below terminates this owned QA window only
            finally:
                if sentinel:sentinel.close()
                if lead:lead.close()
            wait_for(lambda: not addr.exists())
        # Raw screens are only scratch QA captures. Keep readable contact sheets.
        font=ImageFont.truetype(FONT,16)
        for page in range((len(EVENTS)+5)//6):
            jobs=EVENTS[page*6:(page+1)*6]
            sheet=Image.new("RGB",(1350,510*((len(jobs)+1)//2)),(12,15,15))
            d=ImageDraw.Draw(sheet)
            for i,(name,seconds) in enumerate(jobs):
                x=i%2*675;y=i//2*510
                d.text((x+12,y+8),f"{name.upper()}   {seconds:g}s",font=font,fill=(225,225,209))
                with Image.open(root/f"{page*6+i}.png") as im:
                    # Entire window, not a synthetic render: preserve the geometry of off-screen entities.
                    im.thumbnail((650,468),Image.Resampling.LANCZOS)
                    sheet.paste(im,(x+12,y+34))
            sheet.save(OUT/f"kitty-events-{page+1}.png")
        (OUT/"kitty-event-scenes.json").write_text(json.dumps(meta,indent=2))
        print(json.dumps({"events":len(meta),"grid":g,"all_glyphs_braille":True,"screenshots":"kitty-events-*.png"}))
    assert before==config_hashes()
if __name__=="__main__":
    if len(sys.argv)>1 and sys.argv[1]=="--play":playback(Path(sys.argv[2]))
    else:test()
