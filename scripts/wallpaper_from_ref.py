"""Обои из скриншота владельца: UI маскируется, фон достраивается диффузией.

ВНИМАНИЕ: в APK идёт нарисованный `glass/assets/wallpaper.jpg` (v0.26.3), а не результат
этого скрипта. Версия с маской только по капсуле (до x=1200, y=2765) оставила в обоях
правый торец капсулы — он превратился в пунктирную дугу за капсулой (видно в v0.26.4).
Здесь маска закрывает низ кадра целиком; фактуры лепестков скрипт не даёт.

`docs/screens/ios27/home-dark-1.jpg` — изменённый владельцем кадр, он же эталон дока,
поэтому служит источником фона (разрешение владельца). Нарисованные с нуля обои давали
не тот рисунок: у эталона яркое пятно под доком слева, у нас — над доком справа.

Алгоритм: маска UI → уменьшение в 8 раз → диффузия неизвестных ячеек → возврат к
1320×2868 и лёгкое размытие, чтобы не было ступенек.
"""
from pathlib import Path

import numpy as np
from PIL import Image, ImageFilter

ROOT = Path(__file__).resolve().parent.parent
REF = ROOT / "docs" / "screens" / "ios27" / "home-dark-1.jpg"
OUT = ROOT / "glass" / "assets" / "wallpaper.jpg"
SIZE = (1320, 2868)

# Прямоугольники UI в координатах эталона 1280×2788. Маскируется всё, что не обои.
# Границы сняты профилем высокочастотной энергии кадра: ряды иконок идут полосами
# 850…1159, 1172…1484, 1499…1813, 1825…2134, пилюля «Поиск» — 2245…2370.
UI = [
    (0, 0, 1280, 140),  # статус-бар
    (60, 170, 620, 800),  # виджет «Погода» с подписью
    (650, 170, 1220, 800),  # виджет «Календарь» с подписью
    (440, 2245, 840, 2370),  # пилюля «Поиск»
    (0, 2380, 1280, 2788),  # низ кадра целиком: тень капсулы шире её самой
]
# Сетка иконок 4×4: ряды с подписями, по ширине сетки.
for y0, y1 in [(850, 1159), (1172, 1484), (1499, 1813), (1825, 2134)]:
    UI.append((60, y0, 1220, y1))


def mask_of(w: int, h: int) -> np.ndarray:
    m = np.zeros((h, w), bool)
    for x0, y0, x1, y1 in UI:
        m[max(y0, 0):min(y1, h), max(x0, 0):min(x1, w)] = True
    return m


def jacobi(img: np.ndarray, known: np.ndarray, steps: int) -> np.ndarray:
    """Несколько сотен шагов усреднения по 4 соседям: неизвестное тянется к известному."""
    out = img.copy()
    for _ in range(steps):
        pad = np.pad(out, ((1, 1), (1, 1), (0, 0)), mode="edge")
        avg = (pad[:-2, 1:-1] + pad[2:, 1:-1] + pad[1:-1, :-2] + pad[1:-1, 2:]) * 0.25
        out[~known] = avg[~known]
    return out


def fill(ref: Image.Image, mask: Image.Image) -> np.ndarray:
    """Пирамида: на грубом уровне дырки маленькие и заполняются быстро, дальше уточняем."""
    prev = None
    for step in (64, 32):
        size = (max(ref.width // step, 2), max(ref.height // step, 2))
        rgb = np.asarray(ref.resize(size, Image.BOX), dtype=np.float32)
        known = ~(np.asarray(mask.resize(size, Image.BOX)) > 8)
        if prev is not None:
            up = np.asarray(
                Image.fromarray(prev.astype(np.uint8)).resize(size, Image.BILINEAR),
                dtype=np.float32,
            )
            rgb[~known] = up[~known]
        prev = jacobi(rgb, known, 1500)
    return prev


def main() -> None:
    ref = Image.open(REF).convert("RGB")
    w, h = ref.size
    # Маску раздуваем: края иконок и тени попадают в соседние ячейки при уменьшении.
    mask = Image.fromarray(mask_of(w, h).astype(np.uint8) * 255).filter(ImageFilter.MaxFilter(17))

    # 1. Раскладка света — из эталона. Поле гладкое, поэтому его достаточно размыть
    #    и достроить маску: лепестки остаются на своих местах.
    coarse = fill(ref, mask)
    low = np.asarray(
        Image.fromarray(np.clip(coarse, 0, 255).astype(np.uint8)).resize((w, h), Image.BICUBIC),
        dtype=np.float32,
    )

    out = Image.fromarray(np.clip(low, 0, 255).astype(np.uint8))
    out = out.resize(SIZE, Image.BICUBIC)
    out.save(OUT, quality=92, optimize=True)
    print(f"обои: {OUT} {out.size}, {OUT.stat().st_size} Б")


if __name__ == "__main__":
    main()
