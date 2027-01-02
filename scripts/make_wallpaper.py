#!/usr/bin/env python3
"""Обои рабочего стола: процедурный кадр в стиле эталонных обоев iOS 27.

    python3 scripts/make_wallpaper.py [--base кадр.jpg] [--out glass/assets/wallpaper.jpg]

Без `--base` кадр рисуется кодом. С `--base` берётся готовый кадр
(`scripts/assets/wallpaper-frame.jpg` — им сделан текущий фон) и к нему применяется
та же калибровка: рисованные лепестки проще довести в графическом редакторе, а
подгонка низа всё равно считается по эталону.

Зачем свои, а не файл из интернета: обои Apple — чужой объект авторского права, а
приложению нужен кадр, на котором тон стекла капсулы совпадает с эталоном. Поэтому
кадр рисуется кодом (тёмный индиго, лепестки с волосяными кромками, два свечения) и
затем **калибруется по эталону**: нижняя полоса (там, где стоит капсула) подгоняется
по столбцам под яркость и цвет фона `docs/screens/ios27/home-dark-1.jpg`. Без этой
подгонки стекло садится на другой фон и «пиксель в пиксель» недостижим в принципе.

Кадр рисуется в половину разрешения и растягивается: обои гладкие, разницы не видно,
а время счёта вчетверо меньше.
"""
import math
import sys
from pathlib import Path

from PIL import Image, ImageFilter

ROOT = Path(__file__).resolve().parent.parent
REF = ROOT / "docs" / "screens" / "ios27" / "home-dark-1.jpg"
OUT = ROOT / "glass" / "assets" / "wallpaper.jpg"
W, H = 1320, 2868
SS = 2  # рисуем в 1/SS разрешения

# Лепестки: центр, радиусы, поворот в градусах, цвет, плотность.
PETALS = [
    (-0.18, 0.06, 0.62, 0.80, -16, (0x26, 0x21, 0x3E), 0.95),
    (0.78, -0.12, 0.58, 0.66, 18, (0x2C, 0x26, 0x47), 0.90),
    (0.10, 0.42, 1.00, 0.46, -8, (0x1F, 0x1B, 0x34), 0.92),
    (1.08, 0.60, 0.62, 0.74, -13, (0x25, 0x2C, 0x49), 0.88),
    (-0.06, 0.94, 0.80, 0.48, 11, (0x18, 0x15, 0x26), 0.95),
    (0.58, 1.02, 0.58, 0.42, -6, (0x1B, 0x18, 0x2E), 0.92),
    (-0.30, 0.55, 0.55, 0.50, 24, (0x22, 0x1E, 0x38), 0.85),
]
GLOWS = [
    (0.02, 0.02, 0.55, (0x8F, 0xAE, 0xE0), 0.55),
    (1.02, 0.98, 0.50, (0x50, 0x7C, 0xBA), 0.42),
    (0.62, 0.30, 0.45, (0x3E, 0x4C, 0x86), 0.22),
]


def render():
    w, h = W // SS, H // SS
    img = Image.new("RGB", (w, h))
    px = img.load()
    for y in range(h):
        ty = y / h
        # База: тёмный индиго сверху, почти чёрный низ.
        base = (
            int(0x1C + (0x0C - 0x1C) * ty),
            int(0x1B + (0x0C - 0x1B) * ty),
            int(0x30 + (0x14 - 0x30) * ty),
        )
        for x in range(w):
            px[x, y] = base

    # Свечения: складываем аддитивно, мягким радиальным спадом.
    for gx, gy, gr, col, ga in GLOWS:
        cx, cy, r = gx * w, gy * h, gr * max(w, h)
        for y in range(h):
            dy = y - cy
            for x in range(w):
                d = math.hypot(x - cx, dy) / r
                if d >= 1.0:
                    continue
                a = (1.0 - d) ** 2.4 * ga
                p = px[x, y]
                px[x, y] = (
                    min(255, int(p[0] + col[0] * a)),
                    min(255, int(p[1] + col[1] * a)),
                    min(255, int(p[2] + col[2] * a)),
                )

    # Лепестки: надэллипс с волосяной кромкой. Внутри — градиент от тёмной
    # середины к светлому краю: так лепесток читается как изогнутый лист, а не
    # как плоский круг.
    for cx, cy, rx, ry, deg, col, dens in PETALS:
        cx, cy = cx * w, cy * h
        rx, ry = rx * w, ry * h
        cos_d, sin_d = math.cos(math.radians(deg)), math.sin(math.radians(deg))
        rim = 1.6 * SS
        for y in range(h):
            for x in range(w):
                dx, dy = x - cx, y - cy
                u = (dx * cos_d + dy * sin_d) / rx
                v = (-dx * sin_d + dy * cos_d) / ry
                # Надэллипс: углы мягче круга, форма ближе к лепестку.
                r = (abs(u) ** 2.4 + abs(v) ** 2.4) ** (1.0 / 2.4)
                if r > 1.02:
                    continue
                edge = (1.0 - r) * min(rx, ry)
                a = dens if edge >= 0 else dens * max(0.0, 1.0 + edge / (rim * 6))
                # Тёмная середина → светлее к краю.
                lift = 0.0 if edge < 0 else min(1.0, edge / (min(rx, ry) * 0.55))
                lift = lift * lift * 0.55
                tgt = (
                    col[0] + (0x6A - col[0]) * lift,
                    col[1] + (0x66 - col[1]) * lift,
                    col[2] + (0x94 - col[2]) * lift,
                )
                p = px[x, y]
                px[x, y] = (
                    int(p[0] + (tgt[0] - p[0]) * a),
                    int(p[1] + (tgt[1] - p[1]) * a),
                    int(p[2] + (tgt[2] - p[2]) * a),
                )
                if 0 <= edge < rim * 2.2:
                    k = 1.0 - edge / (rim * 2.2)
                    k = k * k * 0.55
                    p = px[x, y]
                    px[x, y] = (
                        min(255, int(p[0] + (0xC8 - p[0]) * k)),
                        min(255, int(p[1] + (0xD8 - p[1]) * k)),
                        min(255, int(p[2] + (0xF2 - p[2]) * k)),
                    )
    return img.resize((W, H), Image.LANCZOS)


def calibrate(img):
    """Низ подгоняем под эталон: капсула стоит на нём, и тон стекла — тоже."""
    ref = Image.open(REF).convert("RGB").resize((W, H), Image.LANCZOS)
    rp, ip = ref.load(), img.load()
    # Целевые и текущие средние по столбцу в полосе фона над капсулой.
    y0, y1 = int(H * 0.845), int(H * 0.872)
    gains = []
    for x in range(W):
        cur = [0, 0, 0]
        tgt = [0, 0, 0]
        n = 0
        for y in range(y0, y1, 3):
            c, t = ip[x, y], rp[x, y]
            for i in range(3):
                cur[i] += c[i]
                tgt[i] += t[i]
            n += 1
        gains.append([min(2.0, (tgt[i] + 2.0) / (cur[i] + 2.0)) for i in range(3)])
    # Сглаживание профиля: иначе видно столбцы.
    smooth = []
    k = 48
    for x in range(W):
        acc = [0.0, 0.0, 0.0]
        m = 0
        for xx in range(max(0, x - k), min(W, x + k), 4):
            for i in range(3):
                acc[i] += gains[xx][i]
            m += 1
        smooth.append([a / m for a in acc])

    fade0, fade1 = int(H * 0.70), int(H * 0.86)
    for y in range(fade0, H):
        t = min(1.0, (y - fade0) / (fade1 - fade0))
        t = t * t * (3 - 2 * t)
        for x in range(W):
            p = ip[x, y]
            g = smooth[x]
            ip[x, y] = (
                min(255, int(p[0] * (1 + (g[0] - 1) * t))),
                min(255, int(p[1] * (1 + (g[1] - 1) * t))),
                min(255, int(p[2] * (1 + (g[2] - 1) * t))),
            )
    return img





# Тело капсулы эталона в зазорах между плитками (y=2594, максимум зазора):
# у эталона стекло прозрачное, поэтому это и есть фон под капсулой.
DOCK_BAND = (0.873, 0.985)
DOCK_POINTS = [(70, 20), (344, 30), (640, 47), (935, 60), (1211, 80)]


def dock_targets(width):
    ref_w = 1280.0
    out = []
    for x in range(width):
        xr = x * ref_w / width
        if xr <= DOCK_POINTS[0][0]:
            out.append(float(DOCK_POINTS[0][1]))
            continue
        if xr >= DOCK_POINTS[-1][0]:
            out.append(float(DOCK_POINTS[-1][1]))
            continue
        for (xa, va), (xb, vb) in zip(DOCK_POINTS, DOCK_POINTS[1:]):
            if xa <= xr <= xb:
                t = (xr - xa) / max(1e-6, xb - xa)
                out.append(va + (vb - va) * t)
                break
    return out


def calibrate_dock(img):
    """Низ под капсулой только поднимаем: тени плиток эталона в фон не запекаем."""
    tgt = dock_targets(W)
    ip = img.load()
    y0, y1 = int(H * DOCK_BAND[0]), int(H * DOCK_BAND[1])
    gains = []
    for x in range(W):
        acc = 0.0
        n = 0
        for y in range(y0, y1, 3):
            p = ip[x, y]
            acc += 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2]
            n += 1
        cur = acc / n
        gains.append(min(1.40, max(1.0, (tgt[x] + 2.0) / (cur + 2.0))))
    smooth = []
    k = 30
    for x in range(W):
        acc = 0.0
        m = 0
        for xx in range(max(0, x - k), min(W, x + k), 3):
            acc += gains[xx]
            m += 1
        smooth.append(acc / m)
    fade0, fade1 = int(H * 0.860), int(H * 0.880)
    for y in range(fade0, H):
        t = min(1.0, (y - fade0) / (fade1 - fade0))
        t = t * t * (3 - 2 * t)
        for x in range(W):
            p = ip[x, y]
            g = 1 + (smooth[x] - 1) * t
            ip[x, y] = (
                min(255, int(p[0] * g)),
                min(255, int(p[1] * g)),
                min(255, int(p[2] * g)),
            )
    return img


def main():
    out = Path(sys.argv[sys.argv.index("--out") + 1]) if "--out" in sys.argv else OUT
    if "--base" in sys.argv:
        base = Path(sys.argv[sys.argv.index("--base") + 1])
        img = calibrate(Image.open(base).convert("RGB").resize((W, H), Image.LANCZOS))
    else:
        img = calibrate(render())
    img = calibrate_dock(img)
    out.parent.mkdir(parents=True, exist_ok=True)
    img.filter(ImageFilter.GaussianBlur(0.6)).save(out, quality=94)
    print(f"обои: {out} ({img.size[0]}×{img.size[1]})")


if __name__ == "__main__":
    main()
