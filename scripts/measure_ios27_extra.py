"""Замеры шести элементов эталонных скриншотов iOS 27: статус-бар, капсула поиска,
док (иконки), радиус карточки, внутренности виджетов, папка.

Запуск:
    python3 scripts/measure_ios27_extra.py [путь/к/кадру ...]

Печатает bbox-ы и цвета в px и pt. Масштаб 3.413 px/pt (кадр 1280 px = 375 pt).
"""
from __future__ import annotations

import sys

import numpy as np
from PIL import Image

PT = 3.413


def load(path):
    im = Image.open(path).convert("RGB")
    return np.asarray(im).astype(int)


def bbox(mask):
    ys, xs = np.nonzero(mask)
    if len(xs) == 0:
        return None
    return int(xs.min()), int(ys.min()), int(xs.max()), int(ys.max())


def pt(px):
    return px / PT


def show(name, box, extra=""):
    if box is None:
        print(f"  {name:28s} не найдено")
        return
    x0, y0, x1, y1 = box
    w, h = x1 - x0 + 1, y1 - y0 + 1
    print(
        f"  {name:28s} x {x0:4d}..{x1:<4d} y {y0:4d}..{y1:<4d} "
        f"{w:4d}x{h:<4d}px = {pt(w):5.1f}x{pt(h):5.1f}pt {extra}"
    )


def region(im, x0, y0, x1, y1):
    return im[y0:y1, x0:x1]


def bright(im, thr=170):
    return im.min(axis=2) > thr


def scan_status(im):
    print("\n== Статус-бар")
    W = im.shape[1]
    left = region(im, 0, 0, 420, 200)
    b = bbox(bright(left, 150))
    show("время (светлые пиксели)", b)
    right = region(im, W - 420, 0, W, 200)
    green = (right[..., 1] > 130) & (right[..., 1] > right[..., 0] + 25) & (right[..., 2] < right[..., 1])
    gb = bbox(green)
    if gb:
        gb = (gb[0] + W - 420, gb[1], gb[2] + W - 420, gb[3])
    show("батарея (зелёная)", gb)
    wb = bbox(bright(right, 120))
    if wb:
        wb = (wb[0] + W - 420, wb[1], wb[2] + W - 420, wb[3])
    show("батарея (контур/заливка)", wb)


def scan_search(im):
    print("\n== Капсула «Поиск» (между сеткой и доком)")
    win = im[2150:2450, :]
    r, g, b = win[..., 0], win[..., 1], win[..., 2]
    mask = (b > r + 14) & (b > 58) & (b < 110) & (r > 30)
    show("капсула", bbox(mask) and (bbox(mask)[0], bbox(mask)[1] + 2150, bbox(mask)[2], bbox(mask)[3] + 2150))
    if mask.any():
        ys, xs = np.nonzero(mask)
        print(f"    средний цвет капсулы: {win[ys, xs].mean(axis=0).round().astype(int)}")
    x0, x1 = im.shape[1] // 2 - 4, im.shape[1] // 2 + 4
    prev = None
    print("    вертикальный профиль центра:")
    for y in range(2150, 2450, 4):
        c = im[y, x0:x1].mean(axis=0).astype(int)
        if prev is None or np.abs(c - prev).max() > 5:
            print(f"      y={y} ({pt(y):6.1f} pt) {c}")
        prev = c


def scan_dock(im):
    print("\n== Док")
    H, W = im.shape[:2]
    win = im[H - 700 :, :]
    base = H - 700
    r, g, b = win[..., 0], win[..., 1], win[..., 2]
    mx = win.max(axis=2)
    mn = win.min(axis=2)
    sat = (mx - mn) > 28
    show("иконки (насыщенные)", bbox(sat) and (bbox(sat)[0], bbox(sat)[1] + base, bbox(sat)[2], bbox(sat)[3] + base))
    cols = np.nonzero(sat.any(axis=0))[0]
    if len(cols):
        groups, start, prev = [], cols[0], cols[0]
        for c in cols[1:]:
            if c - prev > 6:
                groups.append((start, prev))
                start = c
            prev = c
        groups.append((start, prev))
        print("    иконки по x:")
        for a, bb in groups:
            print(f"      x {a:4d}..{bb:<4d} ширина {bb - a + 1:3d}px = {pt(bb - a + 1):5.1f}pt, шаг от предыдущей", end="")
            print(f" {pt(a - groups[groups.index((a, bb)) - 1][0]):5.1f}pt" if groups.index((a, bb)) else "")
    rows = np.nonzero(sat.any(axis=1))[0]
    if len(rows):
        show("иконки по y", (0, rows.min() + base, 0, rows.max() + base))


def scan_card_radius(im):
    print("\n== Радиус карточки «Календарь» (правый виджет)")
    # ищем верхнюю кромку карточки по горизонтали в правой половине
    probe_x = 900
    top = None
    for y in range(150, 400):
        c = im[y, probe_x]
        if abs(int(c[0]) - int(c[1])) < 6 and 30 <= c.mean() <= 70:
            top = y
            break
    if top is None:
        print("  кромка не найдена")
        return
    print(f"  верхняя кромка y={top} ({pt(top):.1f} pt), цвет {im[top + 4, probe_x]}")
    # профиль левого края: по строкам от верха ищем первый пиксель карточки
    prev = None
    print("  врез по строкам (x от левого края карточки):")
    for dy in range(0, 90, 3):
        y = top + dy
        row = im[y, 640:780]
        dark = np.nonzero((np.abs(row[:, 0] - row[:, 1]) < 8) & (row.mean(axis=1) < 40))[0]
        if len(dark) == 0:
            continue
        x = 640 + dark[0]
        if prev is None or x != prev:
            print(f"    dy={dy:2d} y={y} x={x} ({pt(dy):.1f} pt от верха)")
        prev = x


def scan_widget_weather(im):
    print("\n== Виджет «Погода»: полосы и градиент")
    win = im[220:760, 100:640]
    r, g, b = win[..., 0], win[..., 1], win[..., 2]
    blue = (b > r + 25) & (b > 120)
    rows = blue.mean(axis=1)
    print("  вертикальный профиль синего (яркость строк):")
    prev = None
    for i in range(0, win.shape[0], 4):
        v = int(win[i][blue[i]].mean()) if blue[i].any() else 0
        if prev is None or abs(v - prev) > 6:
            print(f"    y={220 + i} ({pt(220 + i):6.1f} pt) яркость {v}")
        prev = v
    # полосы-заглушки: светлее фона
    card = win[blue].mean(axis=0)
    print(f"  средний цвет карточки: {card.round().astype(int)}")
    lighter = (win.mean(axis=2) > card.mean() + 12) & blue
    show("светлые полосы", bbox(lighter) and (bbox(lighter)[0] + 100, bbox(lighter)[1] + 220, bbox(lighter)[2] + 100, bbox(lighter)[3] + 220))


def scan_widget_calendar(im):
    print("\n== Виджет «Календарь»: тексты")
    win = im[220:760, 660:1200]
    base_x, base_y = 660, 220
    red = (win[..., 0] > 120) & (win[..., 0] > win[..., 1] + 40) & (win[..., 0] > win[..., 2] + 40)
    b = bbox(red)
    show("«СРЕДА»", b and (b[0] + base_x, b[1] + base_y, b[2] + base_x, b[3] + base_y))
    white = win.min(axis=2) > 170
    b = bbox(white)
    show("«30» / белое", b and (b[0] + base_x, b[1] + base_y, b[2] + base_x, b[3] + base_y))
    grey = (win.min(axis=2) > 100) & (win.min(axis=2) < 170)
    b = bbox(grey)
    show("вторичный текст", b and (b[0] + base_x, b[1] + base_y, b[2] + base_x, b[3] + base_y))


def scan_folder(im):
    print("\n== Папка (ищем светлую плашку)")
    H, W = im.shape[:2]
    win = im[: H // 2, :]
    r, g, b = win[..., 0], win[..., 1], win[..., 2]
    light = (win.mean(axis=2) > 95) & (win.mean(axis=2) < 200) & ((win.max(axis=2) - win.min(axis=2)) < 26)
    b = bbox(light)
    show("светлая плашка", b)


def main(paths):
    for p in paths:
        im = load(p)
        print(f"\n######## {p}  {im.shape[1]}x{im.shape[0]}")
        scan_status(im)
        scan_search(im)
        scan_dock(im)
        scan_card_radius(im)
        scan_widget_weather(im)
        scan_widget_calendar(im)
        scan_folder(im)


if __name__ == "__main__":
    args = sys.argv[1:] or ["docs/screens/ios27/home-dark-1.jpg"]
    main(args)
