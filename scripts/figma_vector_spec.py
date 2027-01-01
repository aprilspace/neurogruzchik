"""Выгрузка точных значений домашнего экрана iOS 27 из векторного кита Figma.

Источник — локальная копия JSON кита (`apple-resources/figma-ios27/`), узел
`Home Screen - iPhone | Widgets=Small`. Пишет `docs/ios27-vector-spec.json`
и печатает сводку.

Запуск:
    python3 scripts/figma_vector_spec.py [путь/к/ios-ipados-27-community.json]
"""
from __future__ import annotations

import json
import sys
from pathlib import Path

DEFAULT_KIT = "/workspace/apple-resources/figma-ios27/ios-ipados-27-community.json"
HOME = "Home Screen - iPhone"
OUT = Path("docs/ios27-vector-spec.json")


def rgb(c):
    return "#%02X%02X%02X" % tuple(int(round(c.get(k, 0) * 255)) for k in "rgb")


def paint(p):
    t = p.get("type")
    if t == "SOLID":
        op = p.get("opacity", p.get("color", {}).get("a", 1))
        out = rgb(p["color"])
        return out if op == 1 else f"{out}@{op:g}"
    if t.startswith("GRADIENT"):
        stops = [f"{rgb(s['color'])} {s['position']:g}" for s in p.get("gradientStops") or []]
        return f"{t}[{' > '.join(stops)}]"
    return t


def effect(e):
    item = {"type": e.get("type")}
    if e.get("color"):
        item["color"] = rgb(e["color"])
        item["alpha"] = round(e["color"].get("a", 1), 4)
    for k in ("radius", "spread", "offset", "blendMode"):
        if e.get(k) not in (None, {}):
            item[k] = e[k]
    return item


def node_spec(n):
    bb = n.get("absoluteBoundingBox") or {}
    spec = {
        "id": n["id"],
        "name": n.get("name"),
        "type": n.get("type"),
        "w": bb.get("width"),
        "h": bb.get("height"),
    }
    if n.get("cornerRadius") is not None:
        spec["radius"] = n["cornerRadius"]
    fills = [paint(p) for p in n.get("fills") or [] if p.get("visible", True)]
    if fills:
        spec["fills"] = fills
    strokes = [paint(p) for p in n.get("strokes") or [] if p.get("visible", True)]
    if strokes:
        spec["strokes"] = strokes
        spec["strokeWeight"] = n.get("strokeWeight")
        spec["strokeAlign"] = n.get("strokeAlign")
    eff = [effect(e) for e in n.get("effects") or [] if e.get("visible", True)]
    if eff:
        spec["effects"] = eff
    if n.get("type") == "TEXT":
        st = n.get("style") or {}
        spec["text"] = {
            "font": st.get("fontFamily"),
            "size": st.get("fontSize"),
            "weight": st.get("fontWeight"),
            "letterSpacing": st.get("letterSpacing"),
            "lineHeight": st.get("lineHeightPx"),
            "chars": n.get("characters"),
        }
    return spec


def find(root, name, type_=None):
    for c in root.get("children") or []:
        if c.get("name") == name and (type_ is None or c.get("type") == type_):
            return c
    return None


def main(path):
    doc = json.load(open(path, encoding="utf-8"))
    index = {}

    def walk(n):
        index[n["id"]] = n
        for c in n.get("children") or []:
            walk(c)

    walk(doc["document"])
    candidates = [
        v for v in index.values() if v.get("name") == "Widgets=Small" and v.get("type") == "COMPONENT"
    ]
    home = next(
        (
            v
            for v in candidates
            if (v.get("absoluteBoundingBox") or {}).get("width") == 402
            and any(c.get("name") == "Search Field" for c in v.get("children") or [])
        ),
        None,
    )
    if home is None:
        raise SystemExit("не найден компонент «Widgets=Small» класса 402 pt")

    status = find(home, "Status bar")
    icons = find(home, "App Icons")
    search = find(home, "Search Field")
    dock = find(home, "Dock")
    widget = find(home, "Widget")
    glass = find(search, "Glass Effect") if search else None

    rows = [c for c in (icons or {}).get("children") or [] if str(c.get("name", "")).startswith("Row")]
    icons_in_row = [c for c in rows[0].get("children") or []]

    def box(n):
        bb = (n or {}).get("absoluteBoundingBox") or {}
        return [bb.get("width"), bb.get("height")]

    spec = {
        "source": {
            "file": "iOS and iPadOS 27 (Community)",
            "key": "dz3w3TOW6uchDMdLphZKlt",
            "node": home["id"],
            "node_name": home.get("name"),
            "class_width_pt": box(home)[0],
            "note": "значения точные для класса 402 pt; для 375 pt берём пропорции",
        },
        "canvas": {"w": box(home)[0], "h": box(home)[1]},
        "status_bar": {
            "bar": box(status),
            "time_text": node_spec(find(find(status, "Time"), "Time") or {}),
            "island": node_spec(find(find(status, "Frame") or {}, "Dynamic Island") or {}),
        },
        "icon_grid": {
            "area": box(icons),
            "row": box(rows[0]) if rows else None,
            "row_pitch": round(rows[1]["absoluteBoundingBox"]["y"] - rows[0]["absoluteBoundingBox"]["y"], 3)
            if len(rows) > 1
            else None,
            "icon": box(icons_in_row[0]) if icons_in_row else None,
            "icon_cell": box(icons_in_row[2]) if len(icons_in_row) > 2 else None,
            "column_pitch": round(
                icons_in_row[1]["absoluteBoundingBox"]["x"] - icons_in_row[0]["absoluteBoundingBox"]["x"], 3
            )
            if len(icons_in_row) > 1
            else None,
        },
        "search_field": {
            "frame": node_spec(search),
            "glyph": node_spec(next((c for c in search.get("children") or [] if c.get("name") == "Search"), {}))
            if search
            else None,
        },
        "dock": {
            "frame": box(dock),
            "capsule": node_spec(find(dock, "Dock", "FRAME") or {}),
            "icons": [
                node_spec(c) for c in (find(dock, "Dock", "FRAME") or {}).get("children") or []
                if c.get("name") == "App Icons"
            ],
        },
        "widget": {
            "frame": node_spec(widget),
            "name_text": node_spec(find(widget, "Widget Name") or {}),
            "background": node_spec(find(widget, "Background") or {}),
        },
        "glass_effect": node_spec(glass) if glass else None,
    }

    OUT.write_text(json.dumps(spec, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")

    print(f"класс: {spec['canvas']['w']}x{spec['canvas']['h']} pt, узел {home['id']}")
    sb = spec["status_bar"]
    print(f"статус-бар: {sb['bar']}, время {sb['time_text']['text']['size']}/{sb['time_text']['text']['weight']}, "
          f"остров {sb['island']['w']}x{round(sb['island']['h'], 3)} r={sb['island'].get('radius')}")
    g = spec["icon_grid"]
    print(f"сетка: ряд {g['row']}, шаг строк {g['row_pitch']}, иконка {g['icon']}, ячейка {g['icon_cell']}, "
          f"шаг колонок {g['column_pitch']}")
    s = spec["search_field"]
    print(f"поиск: {s['frame']['w']}x{s['frame']['h']} r={s['frame'].get('radius')}, "
          f"глиф {s['glyph']['w']}x{s['glyph']['h']} {s['glyph']['text']['size']}/{s['glyph']['text']['weight']}")
    d = spec["dock"]
    print(f"док: {d['frame']}, капсула {d['capsule']['w']}x{d['capsule']['h']}, иконки {len(d['icons'])}")
    w = spec["widget"]
    print(f"виджет: {w['frame']['w']}x{w['frame']['h']} r={w['frame'].get('radius')}, "
          f"подпись {w['name_text']['text']['size']}/{w['name_text']['text']['weight']}")
    if spec["glass_effect"]:
        print(f"стекло: эффектов {len(spec['glass_effect']['effects'])} ("
              + ", ".join(e["type"] for e in spec["glass_effect"]["effects"]) + ")")
    print(f"записано: {OUT}")


if __name__ == "__main__":
    main(sys.argv[1] if len(sys.argv) > 1 else DEFAULT_KIT)
