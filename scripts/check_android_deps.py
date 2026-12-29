#!/usr/bin/env python3
"""Проверка, что Android-сборка видит нужные зависимости (регрессия ce56ad5).

`neurocore`, `image`, `geo-types`, `imageproc` обязаны быть в обычном `[dependencies]`:
если объявить их только в `cfg(not(target_os = "android"))`, хост-тесты проходят,
а APK не собирается (105 ошибок E0433/E0432). Код 0 — всё в порядке.

`pure-onnx-ocr` из списка убран в A0.4: пре/постобработка OCR теперь своя
(`app/src/ocr_port/`), крейт из зависимостей удалён.
"""

import sys
import tomllib

REQUIRED = ("neurocore", "image", "geo-types", "imageproc")
HOST_ONLY_ALLOWED = ("i-slint-core",)


def main(path: str = "app/Cargo.toml") -> int:
    with open(path, "rb") as fh:
        manifest = tomllib.load(fh)

    common = manifest.get("dependencies", {})
    host_only = manifest.get("target", {}).get('cfg(not(target_os = "android"))', {}).get(
        "dependencies", {}
    )

    problems = []
    for dep in REQUIRED:
        if dep not in common:
            where = "в cfg(not(target_os = \"android\"))" if dep in host_only else "нигде"
            problems.append(f"{dep} объявлен {where}, а нужен в [dependencies]")
    for dep in host_only:
        if dep not in HOST_ONLY_ALLOWED:
            problems.append(
                f"{dep} доступен только на хосте — Android-сборка его не увидит"
            )

    if problems:
        print(f"FAIL {path}:")
        for p in problems:
            print("  -", p)
        return 1

    print(f"OK {path}: {', '.join(REQUIRED)} видны Android-сборке; "
          f"условные: {', '.join(sorted(host_only)) or '—'}")
    return 0


if __name__ == "__main__":
    sys.exit(main(*sys.argv[1:]))
