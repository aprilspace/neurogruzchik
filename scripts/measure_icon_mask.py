#!/usr/bin/env python3
"""Разбор векторной маски иконки из Figma-шаблона (App Icon Template, iOS 27).

Берёт локальную выгрузку REST-API, достаёт путь маски и считает:
  * число кубических сегментов и их распределение по углам;
  * размер угла и прямого участка кромки;
  * профиль кромки по глубине;
  * ошибку простых моделей (круг заданного радиуса, суперэллипс).

Путь маски берётся из локального файла `app-icon-shape.svgpath` (выгружается отдельно
через /v1/files/<key>/nodes?ids=<id>&geometry=paths) или из JSON с `fillGeometry`.

Запуск:
  python3 scripts/measure_icon_mask.py /workspace/apple-resources/figma-ios27/app-icon-shape.svgpath
"""
import json
import re
import sys

import numpy as np


def load_path(source):
    if not source.lstrip().startswith("{"):
        return source.strip()
    doc = json.loads(source)
    return find_in_doc(doc)


def find_in_doc(doc):
    def walk(n):
        yield n
        for c in n.get("children") or []:
            yield from walk(c)

    for n in walk(doc["document"]):
        if n.get("name", "").startswith("App Icon Shape"):
            geo = n.get("fillGeometry") or []
            if geo:
                return geo[0]["path"]
    raise SystemExit("маска не найдена: нужен файл с fillGeometry")


def pick_squircle(path):
    """Возвращает подпуть с наибольшим числом кривых и число сегментов."""
    subs = [s for s in re.split(r"(?=M)", path) if s.strip()]
    best = None
    for sub in subs:
        toks = re.findall(r"[MLCZ]|-?\d+\.?\d*", sub)
        i, cur, pts, curves = 0, None, [], 0
        while i < len(toks):
            c = toks[i]
            i += 1
            if c in "ML":
                cur = np.array([float(toks[i]), float(toks[i + 1])])
                i += 2
                pts.append(cur)
            elif c == "C":
                p1 = np.array([float(toks[i]), float(toks[i + 1])])
                p2 = np.array([float(toks[i + 2]), float(toks[i + 3])])
                p3 = np.array([float(toks[i + 4]), float(toks[i + 5])])
                i += 6
                t = np.linspace(0, 1, 400)[:, None]
                pts.extend(((1 - t) ** 3 * cur + 3 * (1 - t) ** 2 * t * p1
                            + 3 * (1 - t) * t ** 2 * p2 + t ** 3 * p3)[1:])
                curves += 1
                cur = p3
        if best is None or curves > best[1]:
            best = (np.array(pts), curves)
    return best


def profile(pts, half, depth=340):
    ys = np.arange(0, depth, 1.0)
    xs = []
    for y in ys:
        row = pts[(pts[:, 1] >= y - 0.2) & (pts[:, 1] <= y + 0.2)]
        xs.append(row[:, 0].min() if len(row) else np.nan)
    xs = np.array(xs)
    ok = ~np.isnan(xs)
    return ys[ok], xs[ok]


def main():
    pts, curves = pick_squircle(load_path(open(sys.argv[1], encoding="utf-8").read()))
    half = 512.0
    flat = pts[pts[:, 1] < 0.05]
    left = pts[pts[:, 0] < 0.05]
    print(f"кубических сегментов: {curves} → {curves / 4:g} на угол")
    print(f"прямой участок кромки: {flat[:, 0].max() - flat[:, 0].min():.1f} px "
          f"({(flat[:, 0].max() - flat[:, 0].min()) / 1024:.1%} стороны)")
    print(f"угол по кромке: {flat[:, 0].min():.1f} px ({flat[:, 0].min() / 1024:.1%}), "
          f"по вертикали: {left[:, 1].min():.1f} px")

    ys, xs = profile(pts, half)

    def rms(v):
        return float(np.sqrt(np.mean((xs - v) ** 2)))

    def se(n):
        t = np.clip((half - ys) / half, 0, 1)
        return half * (1 - np.clip(1 - t ** n, 0, None) ** (1 / n))

    def arc(r):
        return np.where(ys < r, r - np.sqrt(np.maximum(r ** 2 - (r - ys) ** 2, 0)), 0.0)

    n_best = min(((n, rms(se(n))) for n in np.arange(2, 12, 0.01)), key=lambda z: z[1])
    r_best = min(((r, rms(arc(r))) for r in np.arange(150, 400, 0.25)), key=lambda z: z[1])
    print(f"суперэллипс: n={n_best[0]:.2f}, СКО={n_best[1]:.2f} px")
    print(f"круг: R={r_best[0]:.1f} ({r_best[0] / 1024:.3f} стороны), СКО={r_best[1]:.2f} px")
    print(f"круг R=229 (22.4%): СКО={rms(arc(229)):.2f} px")
    print("профиль (глубина → x):",
          ", ".join(f"{int(y)}→{x:.1f}" for y, x in zip(ys[::25], xs[::25])))
    return 0


if __name__ == "__main__":
    sys.exit(main())
