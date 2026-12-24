#!/usr/bin/env python3
"""Amber: the Player HUD page's pictures of the HUDs it ships, from rendered frames.

    hud_pictures.py SHOTS

SHOTS holds `t<theme>/<hud>/<scene>.png`, 1920x1080, as `hud_preview.py` renders them with
`amber-layout.json` naming the theme. Writes the JPEGs and the table that embeds them
(`appkit/src/player_hud/shipped_pictures/`). The two neutral themes look alike and share theme 0's.
"""
import hashlib
import io
from pathlib import Path
import sys

from PIL import Image

OUT = Path(__file__).resolve().parents[1] / "rust-modules/appkit/src/player_hud/shipped_pictures"
SIZE = (720, 405)
PLAYING, PAUSED, CHAPTERS = "sections-0-episode-playing", "sections-0-episode-paused", "sections-1-episode-paused"
HUDS = [
    ("builtin:classic", "amber", [PAUSED, CHAPTERS]),
    ("com.dgaust.amber.hud.slim", "slim", [PAUSED, CHAPTERS]),
    ("com.dgaust.amber.hud.theatre", "theatre", [PAUSED, CHAPTERS]),
    ("com.dgaust.amber.hud.storyteller", "storyteller", [PLAYING, PAUSED, CHAPTERS]),
    ("com.dgaust.amber.hud.bigbuttons", "bigbuttons", [PAUSED, CHAPTERS]),
]
THEMES = [0, 2, 3, 4, 5]


def main(shots):
    OUT.mkdir(parents=True, exist_ok=True)
    for old in OUT.glob("*.jpg"):
        old.unlink()
    rows, total = [], 0
    for hud_id, name, scenes in HUDS:
        for theme in THEMES:
            for at, scene in enumerate(scenes):
                frame = Image.open(shots / f"t{theme}" / name / f"{scene}.png").convert("RGB").resize(SIZE, Image.LANCZOS)
                out = io.BytesIO()
                frame.save(out, "JPEG", quality=76, optimize=True)
                file = f"{name}-{theme}-{at}.jpg"
                (OUT / file).write_bytes(out.getvalue())
                total += len(out.getvalue())
                rows.append(f'    picture!("{hud_id}", {theme}, "{hashlib.sha256(out.getvalue()).hexdigest()}", "{file}"),')
    (OUT / "table.rs").write_text("// Written by tools/hud_pictures.py.\n&[\n" + "\n".join(rows) + "\n]\n")
    print(len(rows), "pictures,", total, "bytes")


if __name__ == "__main__":
    main(Path(sys.argv[1]))
