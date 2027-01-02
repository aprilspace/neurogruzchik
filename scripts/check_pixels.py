#!/usr/bin/env python3
"""Контрольные точки дока: цвет в кадре 1280×2788 против задания владельца.

Способ сравнения: кадр `docs/screens/preview/screen-1to1.png` (1280×2788,
рендер 1:1) берётся как есть, из него читаются пиксели по списку ниже и
сравниваются с эталонными значениями из задания. Никакого усреднения и
никакого переноса битмапа эталона: сравниваются ровно те пиксели, которые
владелец назвал поимённо.

Код возврата 1, если хотя бы один пиксель не совпал точно.
"""
from __future__ import annotations

import sys
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
FRAME = ROOT / "docs" / "screens" / "preview" / "screen-1to1.png"

# (x, y, R, G, B) — координаты кадра 1280×2788 и цвет эталона из задания.
PIXELS = [
    (66, 58, 51, 52, 57),
    (22, 142, 32, 31, 37),
    (1221, 193, 39, 43, 68),
    (1219, 203, 63, 68, 97),
    (755, 295, 81, 81, 83),
    (720, 293, 30, 30, 30),
]

# Кроп дока в скриптах сверки: (20, 2400) — его левый верхний угол в кадре.
DOCK_CROP = (20, 2400)


def main() -> int:
    frame = Image.open(FRAME).convert("RGB")
    bad = 0
    print("точка (кроп)   цель            кадр            разница")
    for cx, cy, r, g, b in PIXELS:
        x, y = cx + DOCK_CROP[0], cy + DOCK_CROP[1]
        got = frame.getpixel((x, y))
        want = (r, g, b)
        d = tuple(gi - wi for gi, wi in zip(got, want))
        ok = got == want
        bad += 0 if ok else 1
        mark = "ok " if ok else "НЕТ"
        print(f"  ({cx:4d},{cy:3d}) {want!s:16s}{got!s:16s}{d!s:16s}{mark}")
    print(f"\nсовпало точно: {len(PIXELS) - bad} из {len(PIXELS)}")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
