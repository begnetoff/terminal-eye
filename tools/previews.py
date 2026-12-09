#!/usr/bin/env python3
"""Generate development previews directly from the release binary's ANSI cells."""

import argparse
from pathlib import Path
import re
import subprocess
import tempfile

from PIL import Image, ImageDraw, ImageFont

TOKEN = re.compile(r"\x1b\[([0-9;?]*)([A-Za-z])|([^\x1b])")
PAPER = (12, 14, 13)


def cells(ansi):
    x = y = 0
    rgb = (210, 211, 197)
    raster = {}
    for token in TOKEN.finditer(ansi):
        parameters, operation, glyph = token.groups()
        if operation == "H":
            numbers = parameters.split(";")
            y, x = (int(n or 1) - 1 for n in numbers) if len(numbers) == 2 else (0, 0)
        elif operation == "J":
            raster.clear()
        elif operation == "m" and parameters.startswith("38;2;"):
            rgb = tuple(map(int, parameters.split(";")[2:]))
        elif glyph is not None:
            if glyph != " ":
                raster[x, y] = glyph, rgb
            x += 1
    return raster


def frame(binary, temporary, cols, rows, *options):
    subprocess.run(
        [str(binary), "--seed", "8257", "--size", f"{cols}x{rows}",
         "--capture", str(temporary), *options],
        check=True,
    )
    return cells(temporary.read_text())


def draw_raster(image, at, raster, font, cell_width, line, crop):
    draw = ImageDraw.Draw(image)
    x0, y0, x1, y1 = crop
    for (x, y), (glyph, rgb) in raster.items():
        if x0 <= x < x1 and y0 <= y < y1:
            draw.text((at[0] + (x - x0) * cell_width, at[1] + (y - y0) * line), glyph, rgb, font=font)


def sheet(path, tiles, crop, font_path, size, columns=3):
    font = ImageFont.truetype(font_path, size)
    label = ImageFont.truetype(font_path, 14)
    cell_w = font.getlength("X")
    line = size * 1.52
    dw = int((crop[2] - crop[0]) * cell_w + 29)
    dh = int((crop[3] - crop[1]) * line + 37)
    image = Image.new("RGB", (columns * dw, ((len(tiles) + columns - 1) // columns) * dh), PAPER)
    draw = ImageDraw.Draw(image)
    for index, (title, raster) in enumerate(tiles):
        x = index % columns * dw
        y = index // columns * dh
        draw.text((x + 12, y + 10), title.upper().replace("-", " "), (177, 182, 166), font=label)
        draw.line((x + 12, y + 29, x + dw - 12, y + 29), fill=(43, 52, 44))
        draw_raster(image, (x + 12, y + 31), raster, font, cell_w, line, crop)
    image.save(path)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=Path("target/release/eye"))
    parser.add_argument("--out", type=Path, default=Path("examples"))
    parser.add_argument("--font", default="/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Regular.ttf")
    args = parser.parse_args()
    binary = args.binary.resolve()
    args.out.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory() as directory:
        tmp = Path(directory) / "frame.ans"
        profiles = ["lurker", "organism", "nightmare", "abyss", "colony", "minimal"]
        sheet(args.out / "profiles.png",
              [(name, frame(binary, tmp, 138, 56, "--profile", name, "--at", "36")) for name in profiles],
              (0, 0, 138, 56), args.font, 6)
        archetypes = ["observer", "parasite", "blind", "hidden", "broken", "dead", "colony", "false-eye", "hybrid"]
        sheet(args.out / "archetypes.png",
              [(name, frame(binary, tmp, 148, 60, "--archetype", name, "--at", "3.86")) for name in archetypes],
              (29, 2, 143, 49), args.font, 7)
        events = [
            ("stare", 4.2), ("awakening", 10.4), ("intruder", 6.7), ("infection", 8.3), ("fracture", 4.5),
            ("silence", 5.5), ("wrong-blink", 0.82), ("impostor", 8.2), ("witness", 24.0), ("nest", 12.6),
            ("refusal", 6.8), ("watcher-behind", 4.6), ("pulse", 1.3), ("hollow", 4.4), ("migration", 8.4),
        ]
        sheet(args.out / "events.png",
              [(name, frame(binary, tmp, 138, 56, "--event", name, "--at", str(moment))) for name, moment in events],
              (0, 0, 138, 56), args.font, 5.5)
        frame(binary, tmp, 174, 72, "--at", "29")
        (args.out / "nightmare.ans").write_bytes(tmp.read_bytes())
        frame(binary, tmp, 174, 72, "--event", "fracture", "--at", "4.8")
        (args.out / "fracture.ans").write_bytes(tmp.read_bytes())


if __name__ == "__main__":
    main()
