#!/usr/bin/env python3
"""Сверка дока с эталоном: печатает метрики рендера и разницу с эталоном.

    python3 scripts/dock_match.py [кадр.png]

Без аргумента рендерит превью 1280×2788 при 3x (как экран эталона) и меряет его.
Эталонные числа сняты с `docs/screens/ios27/home-dark-1.jpg` тем же способом:
границы капсулы — по пику волосяной кромки, плитки — по перепаду «стекло ↔ тело»
на строке ниже глифов, тело и кромки — по столбцу в поле плитки, глифы — по
пикселям ярче 110 внутри плитки. Код 1, если хоть одна метрика вне допуска.
"""
import subprocess
import sys
import tempfile
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
# Эталон: капсула 1201.5×313 px, плитка 190.5, зазор 105.3, поле 61.8. Абсолютные
# пиксели не сравниваются: у нас ширина капсулы ограничена 376.7 pt, поэтому
# сверяются доли капсулы и яркости (они от размера не зависят). Допуски по
# плитке и зазору шире прочих: внутренняя тень съедает 2 px тела с каждой
# стороны, и граница «стекло ↔ тело» выходит на 4 px уже настоящей.
REF = {
    "плитка / капсула": (0.1586, 0.006),
    "зазор / капсула": (0.0876, 0.007),
    "поле / капсула": (0.0514, 0.004),
    "высота / ширина": (0.2605, 0.004),
    "тело сверху": (31.0, 4),
    "тело снизу": (15.0, 4),
    "кромка плитки, пик": (116.0, 12),
    "кромка капсулы сверху": (132.0, 14),
    "кромка капсулы снизу": (129.0, 14),
}


def luma(p):
    return 0.299 * p[0] + 0.587 * p[1] + 0.114 * p[2]


def measure(path):
    im = Image.open(path).convert("RGB")
    px = im.load()
    w, h = im.size
    xc = w // 2
    col = [(y, luma(px[xc, y])) for y in range(int(h * 0.86), h)]
    top = max(col, key=lambda t: t[1])[0]
    bottom = max((t for t in col if t[0] > top + 60), key=lambda t: t[1])[0]
    glass = luma(px[xc, top + int((bottom - top) * 0.12)])

    # Плитки: на строке ниже глифов тело плитки темнее стекла на 8+ единиц.
    y = top + int((bottom - top) * 0.72)
    row = [luma(px[x, y]) for x in range(w)]
    runs, s = [], None
    for x in range(w):
        dark = row[x] < glass - 6
        if dark and s is None:
            s = x
        elif not dark and s is not None:
            if x - s > 60:
                runs.append((s, x - 1))
            s = None
    if not runs:
        raise SystemExit("плитки не нашлись: рендер не похож на док")

    # Кромка капсулы: первый скачок яркости от края кадра внутрь.
    left = next(x for x in range(4, runs[0][0]) if row[x] > row[x - 4] + 3)
    right = next(x for x in range(w - 5, runs[-1][1], -1) if row[x] > row[x + 4] + 3)

    a, b = runs[0]
    xs = a + 20
    body = [(yy, luma(px[xs, yy])) for yy in range(top, bottom)]
    tile_top = min(yy for yy, v in body if v < glass - 5)
    tile_bot = max(yy for yy, v in body if v < glass - 5)
    span = tile_bot - tile_top
    body_top = max(v for yy, v in body if tile_top + span * 0.10 < yy < tile_top + span * 0.22)
    body_bot = min(v for yy, v in body if tile_bot - span * 0.22 < yy < tile_bot - span * 0.10)
    peaks = sorted(max(luma(px[x, yy]) for yy in range(tile_top - 16, tile_top + 2))
                   for x in range(a + 20, b - 20))
    rim_tile = peaks[len(peaks) // 2]

    gx = [x for x in range(a + 6, b - 6)
          for yy in range(tile_top, tile_bot) if luma(px[x, yy]) > 110]
    glyph = (max(gx) - min(gx) + 1) if gx else 0

    cap_w = right - left
    return {
        "плитка / капсула": (b - a + 1) / cap_w,
        "зазор / капсула": ((runs[1][0] - runs[0][1] - 1) if len(runs) > 1 else 0) / cap_w,
        "поле / капсула": (a - left) / cap_w,
        "высота / ширина": (bottom - top) / cap_w,
        "тело сверху": body_top,
        "тело снизу": body_bot,
        "кромка плитки, пик": rim_tile,
        "кромка капсулы сверху": max(v for yy, v in col if top - 2 <= yy <= top + 4),
        "кромка капсулы снизу": max(v for yy, v in col if bottom - 4 <= yy <= bottom + 2),
        "глиф / плитка": glyph / (b - a + 1),
    }


def main():
    if len(sys.argv) > 1:
        path = sys.argv[1]
    else:
        path = tempfile.mktemp(suffix=".png")
        env = {"CARGO_TARGET_DIR": "/workspace/.build/target-preview", "SCALE": "3",
               "SCREEN": "0", "NAV_LABELS": "0"}
        subprocess.run(["cargo", "run", "--quiet", "--", "1280", "2788", path],
                       cwd=ROOT / "tools" / "preview", check=True,
                       env={**__import__("os").environ, **env})
    got = measure(path)
    print(f"{'метрика':24} {'эталон':>8} {'наш':>8} {'разница':>8}")
    bad = 0
    for k, (ref, tol) in REF.items():
        v = got.get(k, 0)
        d = v - ref
        flag = "" if abs(d) <= tol else "  ← вне допуска"
        bad += bool(flag)
        print(f"{k:24} {ref:8.3f} {v:8.3f} {d:+8.3f}{flag}")
    print(f"глиф / плитка (эталон 0.60…0.87): {got['глиф / плитка']:.3f}")
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
