#!/usr/bin/env python3
"""Замеры официального шаблона иконок Apple iOS 27 (локальные файлы, в git не кладутся).

Что делает:
  * по экспорту иконки 1024×1024 находит маску (squircle) и подбирает показатель
    суперэллипса n;
  * по PSD-шаблону печатает сетку (линии) и диаметры кругов-направляющих.

Запуск:
  python3 scripts/measure_icon_template.py icon.png            # маска
  python3 scripts/measure_icon_template.py template.psd --psd  # сетка шаблона

Требует numpy и pillow; для PSD — psd-tools (pip install psd-tools).
"""
import sys

import numpy as np
from PIL import Image


def mask_from_export(path, thr=8):
    """Маска иконки: крайние светлее-чем-чёрный пиксели строки (снаружи чистый чёрный).
    Внутри бывают тёмные полосы от преломления, поэтому берём крайние, а не прогон."""
    a = np.asarray(Image.open(path).convert("RGB")).astype(int)
    lum = a.mean(2)
    h, w = lum.shape
    mask = np.zeros_like(lum, dtype=bool)
    for y in range(h):
        idx = np.nonzero(lum[y] > thr)[0]
        if len(idx):
            mask[y, idx.min() : idx.max() + 1] = True
    return mask


def fit_superellipse(mask, rows=400, skip=20):
    h, w = mask.shape
    half = min(h, w) / 2.0
    dy, inset = [], []
    for y in range(skip, rows):
        xs = np.nonzero(mask[y])[0]
        if len(xs):
            dy.append(float(y))
            inset.append(float(xs.min()))
    dy = np.array(dy)
    inset = np.array(inset)

    def err(n):
        t = np.clip((half - dy) / half, 0, 1)
        x = half * np.clip(1 - np.abs(t) ** n, 0, None) ** (1 / n)
        return float(np.sum((inset - (half - x)) ** 2))

    n = min(np.arange(3.0, 7.0, 0.02), key=err)
    return float(n), float(err(n)), dy, inset, half


def grid_of_psd(path):
    from psd_tools import PSDImage

    psd = PSDImage.open(path)
    print(f"PSD: {psd.size[0]}×{psd.size[1]}")
    names = [l.name for l in psd]
    print("слои:", names)
    grid = next((l for l in psd if l.name == "Grid"), None)
    if grid is None:
        print("слоя Grid нет")
        return
    al = np.asarray(grid.composite().convert("RGBA"))[..., 3]
    m = al > 8
    cols, rows = m.sum(0), m.sum(1)

    def lines(v, frac=0.5):
        idx = np.where(v > v.max() * frac)[0]
        groups = []
        for i in idx:
            if groups and i - groups[-1][-1] <= 2:
                groups[-1].append(i)
            else:
                groups.append([i])
        return [int(np.mean(g)) for g in groups]

    print("вертикальные линии:", lines(cols))
    print("горизонтальные линии:", lines(rows))
    ys, xs = np.nonzero(m)
    c = (m.shape[0] - 1) / 2
    r = np.hypot(ys - c, xs - c)
    hist, edges = np.histogram(r, bins=200, range=(0, c * 1.5))
    peaks = [round(float((edges[i] + edges[i + 1]) / 2) * 2, 1)
             for i in range(1, len(hist) - 1)
             if hist[i] > hist[i - 1] and hist[i] >= hist[i + 1] and hist[i] > 500]
    print("диаметры кругов, px:", peaks)
    print("доли от стороны:", [round(d / m.shape[0], 3) for d in peaks])


def main():
    path = sys.argv[1]
    if "--psd" in sys.argv:
        grid_of_psd(path)
        return 0
    mask = mask_from_export(path)
    n, e, dy, inset, half = fit_superellipse(mask)
    print(f"{path}: суперэллипс n = {n:.2f} (ошибка {e:.0f})")
    for d in (20, 30, 60, 120, 180, 240, 300):
        i = int(np.interp(d, dy, inset))
        t = max(0.0, (half - d) / half)
        x = half * max(0.0, 1 - t ** n) ** (1 / n)
        print(f"  глубина {d:>3} px: врез замер {i:>3}, модель {round(half - x):>3}")
    row0 = np.nonzero(mask[0])[0]
    if len(row0):
        edge = int(row0.min())
        print(f"  врез на строке 0: {edge} px = {100 * edge / (half * 2):.1f}% стороны")
    return 0


if __name__ == "__main__":
    sys.exit(main())
