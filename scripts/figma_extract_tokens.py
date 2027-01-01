#!/usr/bin/env python3
"""Выгрузка значений из Figma-файла (кит iOS 27) через REST API и сводка в цифрах.

Токен берётся из переменной окружения FIGMA_TOKEN (в код и в git не попадает).
Файл JSON кэшируется в /tmp, чтобы не дёргать API повторно.

Запуск:
  FIGMA_TOKEN=... python3 scripts/figma_extract_tokens.py --key <FILE_KEY>
  python3 scripts/figma_extract_tokens.py --file /tmp/figma_<KEY>.json   # офлайн

Печатает: цвета (hex + сколько раз), радиусы, эффекты (тени/блюр), текстовые стили,
размеры верхнеуровневых фреймов по страницам. Ничего не пишет в репозиторий.
"""
import argparse
import collections
import json
import os
import pathlib
import urllib.request

API = "https://api.figma.com/v1/files/"


def fetch(key, token, cache_dir="/tmp"):
    cache = pathlib.Path(cache_dir) / f"figma_{key}.json"
    if cache.exists():
        print(f"из кэша: {cache}")
        return json.loads(cache.read_text())
    req = urllib.request.Request(API + key, headers={"X-Figma-Token": token})
    with urllib.request.urlopen(req, timeout=600) as resp:
        data = resp.read()
    cache.write_bytes(data)
    print(f"скачано: {cache} ({len(data) // 1024 // 1024} МБ)")
    return json.loads(data)


def hex_of(c):
    r, g, b = (int(round(c.get(k, 0) * 255)) for k in ("r", "g", "b"))
    return f"#{r:02X}{g:02X}{b:02X}"


def walk(node, out):
    out.append(node)
    for child in node.get("children", []) or []:
        walk(child, out)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--key")
    ap.add_argument("--file")
    args = ap.parse_args()

    if args.file:
        doc = json.loads(pathlib.Path(args.file).read_text())
    else:
        token = os.environ.get("FIGMA_TOKEN")
        if not token:
            raise SystemExit("нужен FIGMA_TOKEN в окружении")
        doc = fetch(args.key, token)

    nodes = []
    for page in doc.get("document", {}).get("children", []):
        walk(page, nodes)
    print(f"узлов: {len(nodes)}; страниц: {len(doc.get('document', {}).get('children', []))}")

    colors = collections.Counter()
    radii = collections.Counter()
    effects = collections.Counter()
    text = collections.Counter()
    for n in nodes:
        for f in (n.get("fills") or []) + (n.get("strokes") or []):
            if f.get("visible") is False:
                continue
            if f.get("type") == "SOLID" and "color" in f:
                a = f.get("opacity", 1) * f.get("color", {}).get("a", 1)
                colors[f"{hex_of(f['color'])} @{a:.2f}"] += 1
        if "cornerRadius" in n and isinstance(n["cornerRadius"], (int, float)):
            radii[round(n["cornerRadius"], 1)] += 1
        for k in ("rectangleCornerRadii",):
            if n.get(k):
                radii[tuple(round(v, 1) for v in n[k])] += 1
        for e in n.get("effects") or []:
            effects[f"{e.get('type')} r={e.get('radius')} "
                    f"off={e.get('offset', {}).get('x')},{e.get('offset', {}).get('y')} "
                    f"a={e.get('color', {}).get('a', 1):.2f}"] += 1
        st = n.get("style")
        if isinstance(st, dict) and st.get("fontSize"):
            text[f"{st.get('fontFamily')} {st.get('fontWeight')} "
                 f"{st.get('fontSize')}px lh={st.get('lineHeightPx')} "
                 f"ls={st.get('letterSpacing')}"] += 1

    def top(counter, title, limit=25):
        print(f"\n== {title} ({len(counter)}) ==")
        for k, v in counter.most_common(limit):
            print(f"  {v:>5}×  {k}")

    top(colors, "цвета")
    top(radii, "радиусы")
    top(effects, "эффекты")
    top(text, "текстовые стили")

    print("\n== фреймы верхнего уровня по страницам ==")
    for page in doc.get("document", {}).get("children", []):
        frames = [c for c in page.get("children", []) or []
                  if c.get("type") in ("FRAME", "COMPONENT", "SECTION")]
        print(f"  {page.get('name')}: {len(frames)} фреймов")
        for f in frames[:12]:
            bb = f.get("absoluteBoundingBox") or {}
            print(f"    - {f.get('name')!r} {bb.get('width')}×{bb.get('height')}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
