#!/usr/bin/env python3
"""QA only: contact sheets from real Kitty screenshots and fixed ANSI captures."""
import argparse
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont
import subprocess
import tempfile
import json
from previews import cells, draw_raster

ROOT=Path(__file__).resolve().parents[1]
OUT=ROOT/"examples/overhaul"
FONT="/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Regular.ttf"
EVENTS=[
    ("impossible-blink",.83),("internal-observer",9.),("horizon",13.),
    ("wrong-direction",9.),("retreat",11.),("second-layer",13.),
    ("replacement",10.8),("inward-gaze",10.),("nesting",15.),
    ("dead-reflection",11.),("unblinking",67.),("pupil-fracture",8.),
    ("false-darkness",24.),("imitation",12.),("slow-turn",20.),
    ("absence",11.),("organism",24.),("anatomical-paradox",6.),
    ("deep-pupil",11.),("peripheral-entity",15.),("witness",22.),("migration",8.),
]

def title(draw, at, text, size=15):
    draw.text(at,text,fill=(205,211,194),font=ImageFont.truetype(FONT,size))

def comparisons():
    modes=["low","balanced","high","extreme","ultra"]
    measurements=json.loads((ROOT/"measurements/overhaul-visual.json").read_text())
    canvas=Image.new("RGB",(1530,1630),(12,15,15))
    draw=ImageDraw.Draw(canvas)
    title(draw,(18,10),"EYE / ABOMINATION — REAL KITTY, FIXED SEED AND POSE",23)
    for i,(mode,row) in enumerate(zip(modes,measurements)):
        x=18+(i%2)*754
        y=54+(i//2)*518
        with Image.open(OUT/f"{mode}.png") as original:
            crop=original.crop((95,296,831,773))
        title(draw,(x,y),f"{mode.upper()}  /  {row['font_pt']} pt  /  {row['cols']}×{row['rows']}",17)
        canvas.paste(crop,(x,y+27))
    # True points at original pixel scale magnified only for review.
    with Image.open(OUT/"ultra.png") as im:
        z=im.crop((210,430,350,525)).resize((420,285),Image.Resampling.NEAREST)
    title(draw,(772,1090),"ULTRA / DOTS ×3 (QA CROP)",17)
    canvas.paste(z,(772,1117))
    title(draw,(18,1598),"No graphics protocol. All visible forms are terminal characters.",15)
    canvas.save(OUT/"comparison.png")

def contact_sheets():
    # Use actual emitted symbol+color pairs, not an alternate art renderer.
    font=ImageFont.truetype(FONT,9)
    cw=font.getlength("M")
    line=12
    cols,rows=173,95
    tile=(int(cw*cols)+18,line*rows+38)
    index=[]
    with tempfile.TemporaryDirectory() as temp:
        path=Path(temp)/"frame.ans"
        for page in range(3):
            jobs=EVENTS[page*8:(page+1)*8]
            canvas=Image.new("RGB",(tile[0]*2,tile[1]*((len(jobs)+1)//2)),(8,10,10))
            d=ImageDraw.Draw(canvas)
            for i,(name,seconds) in enumerate(jobs):
                args=[str(ROOT/"target/release/eye"),"--seed","8257","--profile","abomination",
                      "--detail","ultra","--size",f"{cols}x{rows}","--event",name,"--at",str(seconds),
                      "--capture",str(path),"--events","0","--spawn","3"]
                subprocess.run(args,check=True)
                text=path.read_text()
                raster=cells(text)
                assert all(0x2801<=ord(g)<=0x28ff for g,_ in raster.values())
                x=(i%2)*tile[0];y=(i//2)*tile[1]
                title(d,(x+8,y+6),f"{name.upper()}  /  {seconds:g}s",16)
                draw_raster(canvas,(x+8,y+32),raster,font,cw,line,(0,0,cols,rows))
                index.append({"event":name,"seconds":seconds,"seed":8257,"cells":len(raster)})
            # Downscale to manageable contact-sheet size; originals are ANSI not raster assets.
            canvas.thumbnail((1500,2600),Image.Resampling.LANCZOS)
            canvas.save(OUT/f"event-sheet-{page+1}.png")
        (OUT/"event-scenes.json").write_text(json.dumps(index,indent=2))

if __name__=="__main__":
    argparse=argparse.ArgumentParser(description=__doc__)
    argparse.add_argument("--comparison-only",action="store_true")
    args=argparse.parse_args()
    comparisons()
    if not args.comparison_only:contact_sheets()
