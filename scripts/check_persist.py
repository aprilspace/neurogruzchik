#!/usr/bin/env python3
"""Проверка, что окружение переживает перезапуск контейнера.

Overlay (весь `/`, включая `$HOME`) теряется, `/workspace` — постоянный том.
Поэтому Rust, Android SDK, кэш сборки и APK обязаны лежать на `/workspace/.build`.
Скрипт падает, если кто-то вернёт их в `$HOME`.

    python3 scripts/check_persist.py
"""
from __future__ import annotations

import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
SCRIPTS = REPO / "scripts"
PERSIST = Path("/workspace/.build")

errors: list[str] = []
notes: list[str] = []


def fail(msg: str) -> None:
    errors.append(msg)


def run(cmd: list[str], home: str | None = None) -> subprocess.CompletedProcess[str]:
    env = {"PATH": "/usr/local/bin:/usr/bin:/bin", "HOME": home or os.environ.get("HOME", "")}
    return subprocess.run(cmd, cwd=REPO, env=env, capture_output=True, text=True)


def check_scripts_use_persist() -> None:
    """Дефолты скриптов не должны указывать в $HOME."""
    for path in sorted(SCRIPTS.glob("*.sh")):
        if path.name == "persist_env.sh":
            continue
        text = path.read_text(encoding="utf-8")
        for line in text.splitlines():
            if "$HOME/build" in line or "$HOME/rustenv" in line:
                fail(f"{path.name}: путь в $HOME не переживёт перезапуск: {line.strip()}")
        if "build/" in text and "persist_env.sh" not in text and "ANDROID" not in path.name:
            notes.append(f"{path.name}: упоминает build/ без persist_env.sh — проверьте вручную")


def check_persist_root_with_empty_home() -> None:
    """С пустым HOME корень всё равно на постоянном томе."""
    with tempfile.TemporaryDirectory() as home:
        proc = run(
            ["bash", "-c", ". scripts/persist_env.sh && echo \"$PERSIST_ROOT\""],
            home=home,
        )
        got = proc.stdout.strip()
        if not got:
            fail(f"persist_env.sh не вернул PERSIST_ROOT: {proc.stderr.strip()[:200]}")
            return
        if Path(got) != PERSIST:
            fail(f"PERSIST_ROOT={got}, ожидался {PERSIST}")
        if not str(got).startswith("/workspace"):
            fail(f"PERSIST_ROOT={got} не на постоянном томе /workspace")


def check_toolchain_with_empty_home() -> None:
    """Rust и каталог сборки доступны без $HOME."""
    with tempfile.TemporaryDirectory() as home:
        proc = run(
            ["bash", "-c", ". scripts/dev_env.sh >/dev/null 2>&1; echo \"$CARGO_TARGET_DIR\"; cargo --version"],
            home=home,
        )
        out = proc.stdout.strip().splitlines()
        if not out:
            fail("dev_env.sh ничего не вывел")
            return
        target = out[0].strip()
        if not target.startswith(str(PERSIST)):
            fail(f"CARGO_TARGET_DIR={target} не на постоянном томе")
        if len(out) < 2 or not out[1].startswith("cargo "):
            fail(f"cargo недоступен без $HOME: {proc.stderr.strip()[:200]}")


def check_android_layout() -> None:
    """SDK и NDK лежат на постоянном томе; ключевые файлы на месте."""
    sdk = PERSIST / "android" / "sdk"
    ndk = sdk / "ndk"
    java = PERSIST / "android" / "jdk" / "bin" / "java"
    if not sdk.is_dir():
        fail(f"нет Android SDK в {sdk}: после перезапуска ставить заново")
        return
    if not java.is_file():
        fail(f"нет JDK в {java}")
    if not ndk.is_dir() or not any(ndk.iterdir()):
        fail(f"нет NDK в {ndk}")
    if not (sdk / "platforms" / "android-35").is_dir():
        fail("нет platform android-35")
    aapt = sorted(sdk.glob("build-tools/*/aapt2"))
    if not aapt:
        fail("нет build-tools с aapt2")


def check_dist() -> None:
    """Готовый APK и суммы лежат на постоянном томе."""
    dist = PERSIST / "dist"
    if not dist.is_dir():
        notes.append(f"{dist} ещё нет: будет создан при первой сборке")
        return
    if not (dist / "SHA256SUMS.txt").is_file():
        notes.append("в dist нет SHA256SUMS.txt (сборка ещё не публиковалась)")


def check_scripts_have_persist_hook() -> None:
    """Скрипты, которым нужен постоянный том, подключают persist_env.sh."""
    required = [
        "dev_env.sh",
        "android_env.sh",
        "local_apk.sh",
        "publish_release.sh",
        "release_after_qa.sh",
        "disk_guard.sh",
        "dev_test.sh",
        "dev_host_deps.sh",
    ]
    for name in required:
        text = (SCRIPTS / name).read_text(encoding="utf-8")
        if "persist_env.sh" not in text:
            fail(f"{name} не подключает persist_env.sh")


def main() -> int:
    if not shutil.which("bash"):
        print("нет bash", file=sys.stderr)
        return 2
    check_scripts_have_persist_hook()
    check_scripts_use_persist()
    check_persist_root_with_empty_home()
    check_toolchain_with_empty_home()
    check_android_layout()
    check_dist()

    for note in notes:
        print(f"заметка: {note}")
    if errors:
        for e in errors:
            print(f"ОШИБКА: {e}", file=sys.stderr)
        return 1
    print(f"OK: окружение на постоянном томе {PERSIST}, перезапуск его не стирает")
    return 0


if __name__ == "__main__":
    sys.exit(main())
