#!/usr/bin/env python3
"""Сверка дока с эталоном: печатает метрики рендера и разницу с эталоном.

    python3 scripts/dock_match.py [кадр.png [кадр_без_капсулы.png]]

Без аргумента рендерит превью 1280×2788 при 3x (как экран эталона) трижды: с
капсулой, без капсулы (`PROBE_OUT`) и без плиток (`TILES=0`). Границы капсулы и
плиток берутся из масок — разниц кадров, а не по яркости кромки: на обоях яркие
полосы, и поиск «первого скачка» ошибался, а активная плитка светлее остальных и
сливалась со стеклом. Тело и кромки меряются по столбцу в поле плитки, глифы — по
пикселям ярче 110 внутри плитки.

Эталонные числа сняты с `docs/screens/ios27/home-dark-1.jpg` тем же способом.
Абсолютные пиксели не сравниваются: у нас ширина капсулы ограничена 376.7 pt,
поэтому сверяются доли капсулы и яркости (они от размера не зависят). Допуски по
плитке и зазору шире прочих: внутренняя тень съедает 2 px тела с каждой стороны,
и граница «стекло ↔ тело» выходит на 4 px уже настоящей.

Код 1, если хоть одна метрика вне допуска.
"""
import os
import subprocess
import sys
import tempfile
from pathlib import Path

from PIL import Image, ImageChops

ROOT = Path(__file__).resolve().parent.parent
REF = {
    # Доли пересняты по телу плиток на строке без глифов (y=2550), а не по краю
    # кромки: плитка 978…1187 = 210 px, зазор 84.5 px, поле 54 px при капсуле
    # 1201.5 px. Прежние 0.1586/0.0876/0.0514 читались по кромке и были уже
    # настоящей плитки на 20 px — из-за них раскладка дока не совпадала с эталоном.
    "плитка / капсула": (0.1748, 0.006),
    "зазор / капсула": (0.0703, 0.007),
    "поле / капсула": (0.0449, 0.004),
    "высота / ширина": (0.2605, 0.004),
    "тело сверху": (31.0, 4),
    "тело снизу": (15.0, 4),
    "кромка плитки, пик": (116.0, 12),
    "кромка капсулы сверху": (132.0, 14),
    "кромка капсулы снизу": (129.0, 14),
}
# Капсула эталона в пикселях кадра 1280×2788 (docs/IOS27_STYLE.md §19.1).
REF_CAPSULE = (39.5, 2434.0, 1241.0, 2747.0)
REF_SCREEN = ROOT / "docs" / "screens" / "ios27" / "home-dark-1.jpg"


def luma(p):
    return 0.299 * p[0] + 0.587 * p[1] + 0.114 * p[2]


def capsule_box(dock, probe):
    """Маска капсулы: где кадр с капсулой отличается от кадра без неё."""
    a = Image.open(dock).convert("RGB")
    b = Image.open(probe).convert("RGB")
    box = ImageChops.difference(a, b).point(lambda v: 255 if v > 4 else 0).getbbox()
    if box is None:
        raise SystemExit("капсула не нашлась: кадры с капсулой и без неё совпали")
    return box


def tile_box(path, notiles):
    """Границы плиток: где кадр с плитками отличается от кадра без них."""
    a = Image.open(path).convert("RGB")
    b = Image.open(notiles).convert("RGB")
    d = ImageChops.difference(a, b).point(lambda v: 255 if v > 10 else 0)
    box = d.getbbox()
    if box is None:
        raise SystemExit("плитки не нашлись: кадры с плитками и без них совпали")
    return d, box


def tile_runs(mask, box, w):
    px = mask.load()
    _, top, _, bottom = box
    runs, s = [], None
    for x in range(w):
        lit = any(max(px[x, y]) for y in range(top, bottom))
        if lit and s is None:
            s = x
        elif not lit and s is not None:
            if x - s > 40:
                runs.append((s, x - 1))
            s = None
    if s is not None:
        runs.append((s, w - 1))
    return runs


def measure(path, probe, notiles):
    im = Image.open(path).convert("RGB")
    px = im.load()
    w, h = im.size
    left, top, right, bottom = capsule_box(path, probe)
    cap_w = right - left
    cap_h = bottom - top
    mask, tbox = tile_box(path, notiles)
    runs = tile_runs(mask, tbox, w)
    if len(runs) != 4:
        raise SystemExit(f"плиток должно быть четыре, нашли {len(runs)}: {runs}")

    xc = (left + right) // 2
    col = [(y, luma(px[xc, y])) for y in range(max(0, top - 6), min(h, bottom + 6))]

    a, b = runs[0]
    t_top, t_bot = tbox[1], tbox[3] - 1
    th = t_bot - t_top
    xs = a + 12
    body = [(yy, luma(px[xs, yy])) for yy in range(t_top, t_bot)]
    body_top = max(v for yy, v in body if t_top + th * 0.10 < yy < t_top + th * 0.22)
    body_bot = min(v for yy, v in body if t_bot - th * 0.22 < yy < t_bot - th * 0.10)
    peaks = sorted(max(luma(px[x, yy]) for yy in range(t_top - 16, t_top + 2))
                   for x in range(a + 20, b - 20))
    rim_tile = peaks[len(peaks) // 2]

    gx = [x for x in range(a + 6, b - 6)
          for yy in range(t_top, t_bot) if luma(px[x, yy]) > 110]
    glyph = (max(gx) - min(gx) + 1) if gx else 0

    return {
        "плитка / капсула": (b - a + 1) / cap_w,
        "зазор / капсула": (runs[1][0] - runs[0][1] - 1) / cap_w,
        "поле / капсула": (a - left) / cap_w,
        "высота / ширина": cap_h / cap_w,
        "тело сверху": body_top,
        "тело снизу": body_bot,
        "кромка плитки, пик": rim_tile,
        "кромка капсулы сверху": max(v for yy, v in col if top - 2 <= yy <= top + 4),
        "кромка капсулы снизу": max(v for yy, v in col if bottom - 4 <= yy <= bottom + 2),
        "глиф / плитка": glyph / (b - a + 1),
    }, (left, top, right, bottom), (t_top, t_bot)


def compare(path, probe, notiles):
    """Разница с эталоном по капсуле.

    Считается дважды: по всей капсуле и без знаков — знаки у нас свои, они и дают
    основной вклад, а сверяем мы стекло, плитки и кромки. Своя капсула
    масштабируется до эталонной, поэтому сравниваются доли, а не пиксели.
    """
    im = Image.open(path).convert("RGB")
    box = capsule_box(path, probe)
    ours = im.crop(box)
    mask, tbox = tile_box(path, notiles)
    runs = tile_runs(mask, tbox, im.size[0])
    x0, y0, x1, y1 = REF_CAPSULE
    ref = Image.open(REF_SCREEN).convert("RGB").crop((round(x0), round(y0), round(x1), round(y1)))
    sx = ref.size[0] / ours.size[0]
    sy = ref.size[1] / ours.size[1]
    ours = ours.resize(ref.size, Image.LANCZOS)
    a, b = ours.load(), ref.load()
    w, h = ref.size
    # Прямоугольники знаков в координатах эталонной капсулы.
    gy0 = (tbox[1] - box[1]) * sy
    gy1 = (tbox[3] - box[1]) * sy
    gxs = [((r0 - box[0]) * sx, (r1 - box[0]) * sx) for r0, r1 in runs]
    inner = 0.62
    glyphs = []
    for rx0, rx1 in gxs:
        cx = (rx0 + rx1) / 2
        half = (rx1 - rx0) * inner / 2
        glyphs.append((cx - half, cx + half))

    def inside_glyph(xx, yy):
        if not (gy0 + (gy1 - gy0) * 0.19 < yy < gy0 + (gy1 - gy0) * 0.81):
            return False
        return any(g0 <= xx <= g1 for g0, g1 in glyphs)

    all_d, clean_d = [], []
    for yy in range(0, h, 2):
        for xx in range(0, w, 2):
            d = abs(luma(a[xx, yy]) - luma(b[xx, yy]))
            all_d.append(d)
            if not inside_glyph(xx, yy):
                clean_d.append(d)
    all_d.sort()
    clean_d.sort()
    n = len(clean_d)
    return {
        "медиана |Δluma| (всё)": all_d[len(all_d) // 2],
        "медиана |Δluma| без знаков": clean_d[n // 2],
        "среднее |Δluma| без знаков": sum(clean_d) / n,
        "p95 |Δluma| без знаков": clean_d[int(n * 0.95)],
        "доля ≤ 8 без знаков": sum(1 for d in clean_d if d <= 8) / n,
    }


def render(out, probe, notiles):
    env = {"CARGO_TARGET_DIR": "/workspace/.build/target-preview", "SCALE": "3",
           "SCREEN": "0", "NAV_LABELS": "0", "PROBE_OUT": probe}
    subprocess.run(["cargo", "run", "--quiet", "--", "1280", "2788", out],
                   cwd=ROOT / "tools" / "preview", check=True,
                   env={**os.environ, **env})
    subprocess.run(["cargo", "run", "--quiet", "--", "1280", "2788", notiles],
                   cwd=ROOT / "tools" / "preview", check=True,
                   env={**os.environ, **env, "TILES": "0"})


COLLAGE = ROOT / "docs" / "screens" / "preview"
# Кроп дока в кадре 1280×2788: капсула и плитки целиком, с полями под тень.
DOCK_CROP = (20, 2400, 1260, 2790)


def _label(im, text):
    from PIL import ImageDraw, ImageFont

    draw = ImageDraw.Draw(im)
    font = ImageFont.truetype("/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf", 22)
    draw.rectangle((0, 0, 12 + int(draw.textlength(text, font=font)), 32), fill=(0, 0, 0))
    draw.text((6, 4), text, font=font, fill=(240, 240, 240))


def collage(path):
    """Склейка «эталон / было / стало» — обязательный артефакт правки интерфейса.

    `было` берётся из прошлого `dock-after.png`: он же перезаписывается текущим
    кадром, поэтому следующая правка снова получит честное «до».
    """
    from PIL import Image

    if not REF_SCREEN.exists():
        print("склейка: нет эталона, пропущено")
        return
    COLLAGE.mkdir(parents=True, exist_ok=True)
    ref = Image.open(REF_SCREEN).convert("RGB").crop(DOCK_CROP)
    after = Image.open(path).convert("RGB")
    now = after.crop(DOCK_CROP)
    was_path = COLLAGE / "dock-after.png"
    was = Image.open(was_path).convert("RGB") if was_path.exists() else ref
    tag = subprocess.run(["git", "describe", "--tags", "--abbrev=0"], cwd=ROOT,
                         capture_output=True, text=True).stdout.strip()
    ref.save(COLLAGE / "dock-ref.png")
    was.save(COLLAGE / "dock-before.png")
    now.save(was_path)
    after.save(COLLAGE / "screen-after.jpg", quality=92)

    width = 620
    k = width / (DOCK_CROP[2] - DOCK_CROP[0])
    height = int((DOCK_CROP[3] - DOCK_CROP[1]) * k)
    rows = [("эталон", ref), (f"было {tag}" if tag else "было", was), ("стало", now)]
    out = Image.new("RGB", (width, (height + 10) * len(rows)), (8, 8, 10))
    for i, (name, img) in enumerate(rows):
        tile = img.resize((width, height), Image.LANCZOS)
        _label(tile, name)
        out.paste(tile, (0, i * (height + 10)))
    out.save(COLLAGE / "dock-compare.png")
    print(f"склейка: {COLLAGE / 'dock-compare.png'} (было {tag or '—'})")
    # Ссылки в отчёт владельцу — готовыми, чтобы не собирать их руками каждый раз.
    remote = subprocess.run(["git", "remote", "get-url", "origin"], cwd=ROOT,
                            capture_output=True, text=True).stdout.strip()
    slug = remote.rsplit("github.com", 1)[-1].strip(":/").removesuffix(".git")
    if slug:
        base = f"https://github.com/{slug}/blob/main/docs/screens/preview"
        print("ссылки для отчёта:")
        print(f"  эталон, кроп дока: {base}/dock-ref.png")
        print(f"  было ({tag or 'прошлый кадр'}): {base}/dock-before.png")
        print(f"  стало: {base}/dock-after.png")
        print(f"  склейка: {base}/dock-compare.png")


def main():
    if len(sys.argv) > 3:
        path, probe, notiles = sys.argv[1], sys.argv[2], sys.argv[3]
    elif len(sys.argv) > 1:
        path = sys.argv[1]
        probe = tempfile.mktemp(suffix="-probe.png")
        notiles = tempfile.mktemp(suffix="-notiles.png")
        render(path, probe, notiles)
    else:
        path = tempfile.mktemp(suffix=".png")
        probe = tempfile.mktemp(suffix="-probe.png")
        notiles = tempfile.mktemp(suffix="-notiles.png")
        render(path, probe, notiles)
    got, box, tbox = measure(path, probe, notiles)
    print(f"капсула: {box[2] - box[0]}×{box[3] - box[1]} px в {box}, "
          f"плитка {tbox[1]}…{tbox[0]} px")
    print(f"{'метрика':24} {'эталон':>8} {'наш':>8} {'разница':>8}")
    bad = 0
    for k, (ref, tol) in REF.items():
        v = got.get(k, 0)
        d = v - ref
        flag = "" if abs(d) <= tol else "  ← вне допуска"
        bad += bool(flag)
        print(f"{k:24} {ref:8.3f} {v:8.3f} {d:+8.3f}{flag}")
    print(f"глиф / плитка (эталон 0.60…0.87): {got['глиф / плитка']:.3f}")
    if REF_SCREEN.exists():
        print("— разница с эталоном по капсуле —")
        for k, v in compare(path, probe, notiles).items():
            print(f"{k:24} {v:8.3f}")
    collage(path)
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
