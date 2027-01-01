#!/usr/bin/env python3
"""Замеры эталонных скриншотов iOS 27 (тёмная тема).

Зачем: чтобы «как на айфоне» было числом, а не на глаз. Скрипт находит плитки иконок
и док по нейтральному тёмному фону (обои синеватые), считает размеры в пикселях и
переводит их в пункты по ширине экрана.

Запуск: python3 scripts/measure_ios27.py docs/screens/ios27/home-dark-1.jpg
Требует pillow и numpy (окружение разработчика, в APK не попадают).
"""
import sys

import numpy as np
from PIL import Image

SCREEN_PT = 375.0  # класс 375×812 pt; проверка — плитка иконки ≈60 pt


def main():
    path = sys.argv[1] if len(sys.argv) > 1 else "docs/screens/ios27/home-dark-1.jpg"
    im = np.asarray(Image.open(path).convert("RGB")).astype(int)
    h, w, _ = im.shape
    scale = w / SCREEN_PT
    br = im[..., 2] - im[..., 0]
    lum = im.mean(2)
    pt = lambda px: round(px / scale, 1)  # noqa: E731

    def tile(y, x):
        return br[y, x] <= 6 and lum[y, x] < 60

    def runs(flags, min_len):
        e = np.diff(flags.astype(int))
        s = list(np.where(e == 1)[0] + 1)
        t = list(np.where(e == -1)[0] + 1)
        if flags[0]:
            s = [0] + s
        if flags[-1]:
            t = t + [len(flags)]
        return [(int(a), int(b)) for a, b in zip(s, t) if b - a >= min_len]

    print(f"кадра: {w}×{h} px; масштаб {scale:.3f} px/pt (экран {SCREEN_PT:.0f} pt)")

    # Плитки по вертикали: столбец x=110 левее глифов.
    rows = runs(np.array([tile(y, 110) for y in range(h)]), 50)
    print("плитки по x=110 (y0,y1,высота):", rows)

    # Границы первой плитки: берём непрерывные участки шириной 150..260 px
    # (плитка ≈60 pt); глиф внутри рвёт участок, поэтому минимум/максимум по строкам.
    left = right = None
    if rows:
        y0, y1 = rows[0]
        for y in range(y0 + 10, y1 - 10):
            flags = np.array([tile(y, x) for x in range(0, w // 2)])
            for a, b in runs(flags, 140):
                if b - a <= 260 and a < 300:
                    left = a if left is None else min(left, a)
                    right = b if right is None else max(right, b)
        if left is not None:
            print(f"плитка 1: x {left}..{right}")
            print(f"  ширина {right - left} px → {pt(right - left)} pt")
            # Зазор: ближайшая плитка справа ищется по всем строкам ряда.
            starts = []
            for y in range(y0 + 40, y1 - 40):
                flags = np.array([tile(y, x) for x in range(right + 20, w // 2)])
                found = [a for a, b in runs(flags, 120)]
                if found:
                    starts.append(right + 20 + found[0])
            if starts:
                gap = min(starts) - right
                print(f"  зазор {gap} px → {pt(gap)} pt; поле слева {left} px → {pt(left)} pt")
            # Высота: первая и последняя точка плитки в полосе ряда (глиф внутри
            # рвёт участок, поэтому берём крайние, а не непрерывный прогон).
            cx = (left + right) // 2
            ys = [y for y in range(max(0, y0 - 40), min(h, y1 + 40)) if tile(y, cx)]
            if ys:
                print(f"  высота {ys[-1] - ys[0] + 1} px → {pt(ys[-1] - ys[0] + 1)} pt")

    if rows:
        y0 = rows[0][0]
        print(f"  шаг строк: {[rows[i + 1][0] - rows[i][0] for i in range(len(rows) - 1)]} px"
              f" → {[pt(rows[i + 1][0] - rows[i][0]) for i in range(len(rows) - 1)]} pt")

        # Скругление: врез левого края по строкам от верхней кромки.
        prof = []
        for y in range(y0 - 6, y0 + 46):
            xs_row = [x for x in range(left - 10, left + 160) if tile(y, x)]
            prof.append(xs_row[0] if xs_row else None)
        base = min(p for p in prof if p is not None)
        insets = [(p - base) if p is not None else None for p in prof]
        print("  профиль вреза:", insets)

        # Подпись под плиткой.
        y1 = rows[0][1]
        ys, xs_lbl = np.nonzero((lum > 170)[y1 + 10 : y1 + 70, left:right])
        if len(ys):
            hh = int(ys.max() - ys.min() + 1)
            print(f"подпись: глифы {hh} px → {pt(hh)} pt (кегль ≈ {round(hh / scale / 0.72, 1)} pt)")

    print("\nфон плитки (x=200):")
    for y in (880, 900, 1040, 1060, 1075):
        print(f"  y={y}: {list(im[y, 200])}")

    print("\nобои:")
    for name, (y, x) in {"верх": (150, 640), "центр": (1400, 640),
                         "низ": (2500, 640), "лев.край": (1500, 20)}.items():
        print(f"  {name}: {list(im[y, x])}")

    print("\nдок, срез по x=640:")
    for y in range(2420, 2780, 40):
        print(f"  y={y}: {list(im[y, 640])}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
