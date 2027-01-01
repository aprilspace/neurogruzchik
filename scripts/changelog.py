#!/usr/bin/env python3
"""Ченжлог релиза: коммиты от предыдущего тега до указанного, сгруппированные по типу."""

import argparse
import re
import subprocess
import sys

GROUPS = [
    ("feat", "Новое"),
    ("perf", "Скорость и память"),
    ("fix", "Исправления"),
    ("refactor", "Внутреннее устройство"),
    ("docs", "Документация"),
    ("test", "Тесты"),
    ("ci", "Сборка и CI"),
    ("revert", "Откаты"),
    ("chore", "Прочее"),
]


def git(*args):
    return subprocess.run(["git", *args], capture_output=True, text=True)


RELEASE_TAG_RE = re.compile(r"^v\d+\.\d+\.\d+$")


def previous_tag(tag):
    """Ближайший релизный тег-предок: теги вида v0.7.3-local пропускаем и идём дальше."""
    out = git("tag", "--merged", f"{tag}^", "--sort=-creatordate")
    if out.returncode != 0:
        return ""
    for name in out.stdout.split():
        if RELEASE_TAG_RE.match(name):
            return name
    return ""


def tag_exists(tag):
    return git("rev-parse", "--verify", "--quiet", f"refs/tags/{tag}").returncode == 0


def commits(prev, tag):
    spec = f"{prev}..{tag}" if prev else tag
    out = git("log", "--no-merges", "--pretty=%s", spec)
    if out.returncode != 0:
        return []
    # Повторный прогон релиза даёт коммиты с одинаковым заголовком: в списке они лишние.
    seen = []
    for line in out.stdout.splitlines():
        subject = line.strip()
        if subject and subject not in seen:
            seen.append(subject)
    return seen


def group(subject):
    head = subject.split(":", 1)[0]
    kind = head.split("(", 1)[0].split("+", 1)[0].strip().lower()
    for prefix, title in GROUPS:
        if kind == prefix:
            return title
    return GROUPS[-1][1]


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--tag", required=True, help="релизный тег, например v0.7.3")
    parser.add_argument("--previous", default="", help="предыдущий тег (по умолчанию ищется сам)")
    args = parser.parse_args()

    if not tag_exists(args.tag):
        print(f"тег {args.tag} не найден — ченжлог не построить", file=sys.stderr)
        return 1

    prev = args.previous or previous_tag(args.tag)
    subjects = commits(prev, args.tag)
    if not subjects:
        print(
            f"пустой диапазон {prev or '<начало>'}..{args.tag}: ченжлог не построить",
            file=sys.stderr,
        )
        return 1

    by_group = {}
    for subject in subjects:
        by_group.setdefault(group(subject), []).append(subject)

    print("### Что изменилось" + (f" с {prev}" if prev else ""))
    print()
    for _, title in GROUPS:
        items = by_group.get(title)
        if not items:
            continue
        print(f"**{title}**")
        print()
        for subject in items:
            print(f"- {subject}")
        print()
    return 0


if __name__ == "__main__":
    sys.exit(main())
