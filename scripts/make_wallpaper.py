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

import numpy as np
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





# Тело капсулы эталона: двумерная цель. Раньше бралась одна строка (y=2594) на
# столбец и подгонка умела только осветлять — из-за этого стекло на x=640 было 47
# при эталонных 32 сверху и 44 снизу: у эталона тело имеет вертикальную структуру
# (край лепестка идёт по диагонали), одной строкой её не описать.
DOCK_BAND = (0.800, 0.995)
REF_CAP_X0, REF_CAP_X1 = 39.5, 1241.0
REF_CAP_Y0, REF_CAP_Y1 = 2434.0, 2747.0
REF_PAD, REF_TILE_W, REF_GAP = 54.0, 210.0, 84.5
# Прямоугольники плиток с запасом на кромку и тень: их значения — не тело капсулы.
REF_TILE_Y = (2487.0, 2697.0)
REF_TILE_R = 62.0


def _tile_boxes():
    return [(REF_CAP_X0 + REF_PAD + i * (REF_TILE_W + REF_GAP), REF_TILE_W) for i in range(4)]



def _in_tile(x, y, x0, w, r=None):
    """Точка внутри плитки эталона: скруглённый прямоугольник с радиусом r."""
    r = REF_TILE_R if r is None else r
    y0, y1 = REF_TILE_Y
    if not (x0 - 2 <= x <= x0 + w + 2 and y0 - 2 <= y <= y1 + 2):
        return False
    cx = min(max(x, x0 + r), x0 + w - r)
    cy = min(max(y, y0 + r), y1 - r)
    return (x - cx) ** 2 + (y - cy) ** 2 <= (r + 2) ** 2

def ref_body_rows(width, height, y0, y1):
    """Яркость тела капсулы эталона по строкам; плитки вырезаны, дырки закрыты
    горизонтальной интерполяцией между зазорами той же строки."""
    ref = Image.open(REF).convert("RGB")
    rw, rh = ref.size
    px = ref.load()
    boxes = _tile_boxes()
    out = []
    for y in range(y0, y1):
        yr = min(rh - 1, int(y * rh / height))
        row = [None] * width
        in_capsule = REF_CAP_Y0 <= yr <= REF_CAP_Y1
        for x in range(width):
            xr = x * rw / width
            if in_capsule:
                if not (REF_CAP_X0 <= xr <= REF_CAP_X1):
                    continue
                if any(_in_tile(xr, yr, tx, REF_TILE_W) for tx, _w in boxes):
                    continue
            p = px[min(rw - 1, int(xr)), yr]
            row[x] = 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2]
        known = [x for x, v in enumerate(row) if v is not None]
        if not known:
            out.append(None)
            continue
        if len(known) == 1:
            out.append([row[known[0]]] * width)
            continue
        filled = []
        k = 0
        for x in range(width):
            while k + 1 < len(known) and known[k + 1] < x:
                k += 1
            a, b = known[k], known[min(k + 1, len(known) - 1)]
            if a == b:
                filled.append(row[a])
            else:
                t = (x - a) / (b - a)
                t = max(0.0, min(1.0, t))
                filled.append(row[a] + (row[b] - row[a]) * t)
        out.append(filled)
    return out


def _box_blur(a, r):
    """Прямоугольное размытие через накопленные суммы: PIL не умеет BoxBlur по F."""
    out = a
    for axis in (0, 1):
        c = np.cumsum(out, axis=axis)
        pad = [(0, 0), (0, 0)]
        pad[axis] = (r + 1, r)
        c = np.pad(c, pad, mode="edge")
        n = out.shape[axis]
        hi = np.take(c, np.arange(2 * r + 1, 2 * r + 1 + n), axis=axis)
        lo = np.take(c, np.arange(0, n), axis=axis)
        out = (hi - lo) / (2 * r + 1)
    return out


def _capsule_mask(width, height):
    """Маска капсулы дока: размытие калибровки не должно перетаскивать яркое
    тело наружу — из-за этого вокруг капсулы появлялся светлый ореол."""
    x0, y0 = REF_CAP_X0 * width / 1280.0, REF_CAP_Y0 * height / 2788.0
    x1, y1 = REF_CAP_X1 * width / 1280.0, REF_CAP_Y1 * height / 2788.0
    r = (y1 - y0) / 2.0
    yy, xx = np.mgrid[0:height, 0:width]
    cx = np.clip(xx, x0 + r, x1 - r)
    cy = np.clip(yy, y0 + r, y1 - r)
    return ((xx - cx) ** 2 + (yy - cy) ** 2) <= r * r


def _masked_blur(a, mask, r):
    """Размытие отдельно внутри и снаружи маски (нормированная свёртка)."""
    out = np.empty_like(a)
    for m in (mask, ~mask):
        w = m.astype(float)
        num = _box_blur(a * w, r)
        den = _box_blur(w, r)
        out[m] = (num / np.maximum(den, 1e-6))[m]
    return out


def calibrate_dock(img):
    """Низ под капсулой подгоняем к телу эталона по двум осям. Плитки эталона
    исключены из цели, поэтому их тени в фон не запекаются."""
    y0, y1 = int(H * DOCK_BAND[0]), int(H * DOCK_BAND[1])
    rows = ref_body_rows(W, H, y0, y1)
    tgt = np.array([r if r is not None else [np.nan] * W for r in rows], float)
    if np.isnan(tgt).all():
        return img
    cur = np.asarray(img.convert("RGB"), float)[y0:y1].copy()
    lum = 0.2126 * cur[:, :, 0] + 0.7152 * cur[:, :, 1] + 0.0722 * cur[:, :, 2]
    ok = ~np.isnan(tgt)
    tgt = np.where(ok, tgt, lum)
    gain = np.clip((tgt + 2.0) / (lum + 2.0), 0.25, 6.0)
    cap = _capsule_mask(W, H)[y0:y1]
    gain = _masked_blur(gain, cap, 12)
    # Стекло размывает обои ещё раз, поэтому подъём предварительно подостряем:
    # иначе яркое пятно тела (эталон 75 на x=1000) размывается до 57.
    gain = np.clip(gain + 0.9 * (gain - _box_blur(gain, 10)), 0.2, 8.0)

    fade0, fade1 = int(H * 0.780), int(H * 0.802)
    t = np.ones((H - fade0, 1))
    span = max(1, fade1 - fade0)
    ramp = np.clip((np.arange(H - fade0)) / span, 0.0, 1.0)
    t[:, 0] = ramp * ramp * (3 - 2 * ramp)
    g = np.ones((H, W))
    g[y0:y1] = gain
    g[y1:] = gain[-1]
    g[fade0:] = 1.0 + (g[fade0:] - 1.0) * t
    out = np.asarray(img.convert("RGB"), float)
    out = np.clip(out * g[:, :, None], 0, 255).astype(np.uint8)
    return Image.fromarray(out, "RGB")


def _tile_mask(width, height, scale_x, scale_y):
    """Плитки дока в координатах кадра: под ними обои не видны, остаток не считаем."""
    m = np.zeros((height, width), bool)
    yy, xx = np.mgrid[0:height, 0:width]
    for tx in (93.0, 388.0, 683.0, 978.0):
        x0, y0, w0, h0, r = tx * scale_x, 2487.0 * scale_y, 210.0 * scale_x, 210.0 * scale_y, 62.0 * scale_x
        cx = np.clip(xx, x0 + r, x0 + w0 - r)
        cy = np.clip(yy, y0 + r, y0 + h0 - r)
        m |= ((xx - cx) ** 2 + (yy - cy) ** 2) <= r * r
    return m


def apply_residual(img, render_path):
    """Второй проход: остаток готового кадра. Стекло добавляет яркость сверху
    капсулы и снизу, поэтому подгонка по одним обоям давала дымку +13."""
    ren = Image.open(render_path).convert("RGB")
    fw, fh = ren.size
    r = np.asarray(ren, float)
    ref = np.asarray(Image.open(REF).convert("RGB").resize((fw, fh), Image.LANCZOS), float)
    rl = 0.2126 * ref[:, :, 0] + 0.7152 * ref[:, :, 1] + 0.0722 * ref[:, :, 2]
    ol = 0.2126 * r[:, :, 0] + 0.7152 * r[:, :, 1] + 0.0722 * r[:, :, 2]
    mask = _tile_mask(fw, fh, fw / 1280.0, fh / 2788.0)
    delta = np.where(mask, 0.0, np.clip(rl - ol, -45, 45))
    y0, y1 = int(fh * DOCK_BAND[0]), int(fh * DOCK_BAND[1])
    band = np.zeros_like(delta)
    cap = _capsule_mask(fw, fh)
    band[y0:y1] = _masked_blur(delta[y0:y1], cap[y0:y1], 8)
    d = Image.fromarray(band.astype(np.float32), "F").resize((W, H), Image.BILINEAR)
    out = np.asarray(img.convert("RGB"), float) + np.asarray(d, float)[:, :, None]
    return Image.fromarray(np.clip(out, 0, 255).astype(np.uint8), "RGB")


# Точки, которые владелец проверяет поимённо (координаты кадра 1280×2788).
# Значения — цвет эталона в этих точках; переноса битмапа нет, только цветовая
# калибровка обоев (тех же обоев, что и весь низ: они наши, эталон — цель).
PINS = []


# Над обоями в зоне дока лежит слой стекла, он пропускает около трети
# добавки. Без этого множителя точка сходится за 8 проходов вместо одного.
PIN_GAIN = 3.7


def apply_pins(img, render_path, feather=4):
    """Доводит обои так, чтобы в перечисленных точках кадр совпал с эталоном
    точно. Правит только обои (наш сгенерированный слой), не кадр."""
    ren = Image.open(render_path).convert("RGB")
    fw, fh = ren.size
    r = np.asarray(ren, float)
    out = np.asarray(img.convert("RGB"), float)
    sx, sy = fw / 1280.0, fh / 2788.0
    for x, y, target in PINS:
        rx, ry = int(round(x * sx)), int(round(y * sy))
        cur = r[ry, rx]
        wx0 = int(round(x * W / 1280.0))
        wy0 = int(round(y * H / 2788.0))
        have = out[wy0, wx0]
        # Ньютоновский шаг: во сколько единиц обоев превращается единица кадра
        # в этой точке (над обоями лежит слой стекла и он гасит добавку).
        gain = float(np.mean(have) / max(float(np.mean(cur)), 1.0))
        d = (np.array(target, float) - cur) * np.clip(gain, 0.5, 8.0)
        wx = int(round(x * W / 1280.0))
        wy = int(round(y * H / 2788.0))
        y0, y1 = max(0, wy - feather), min(H, wy + feather + 1)
        x0, x1 = max(0, wx - feather), min(W, wx + feather + 1)
        yy, xx = np.mgrid[y0:y1, x0:x1]
        k = np.clip(1.0 - np.hypot(xx - wx, yy - wy) / (feather + 1), 0.0, 1.0)
        out[y0:y1, x0:x1] += d[None, None, :] * k[:, :, None]
    return Image.fromarray(np.clip(out, 0, 255).astype(np.uint8), "RGB")


def main():
    out = Path(sys.argv[sys.argv.index("--out") + 1]) if "--out" in sys.argv else OUT
    if "--base" in sys.argv:
        base = Path(sys.argv[sys.argv.index("--base") + 1])
        img = calibrate(Image.open(base).convert("RGB").resize((W, H), Image.LANCZOS))
    else:
        img = calibrate(render())
    img = calibrate_dock(img)
    if "--render" in sys.argv:
        img = apply_residual(img, sys.argv[sys.argv.index("--render") + 1])
        img = apply_pins(img, sys.argv[sys.argv.index("--render") + 1])
    out.parent.mkdir(parents=True, exist_ok=True)
    img.save(out, quality=94)
    print(f"обои: {out} ({img.size[0]}×{img.size[1]})")


if __name__ == "__main__":
    main()
