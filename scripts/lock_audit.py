#!/usr/bin/env python3
"""Аудит лока этапа для технадзора: ищет то, что лок должен был не пустить.

Проверяется по истории git с даты `since` из docs/STAGE.lock:
  - теги (при активном локе публикация запрещена);
  - файлы docs/qa/* (при активном локе QA запрещён);
  - подъём версии в app/Cargo.toml и core/Cargo.toml.

Коды выхода: 0 — нарушений нет (или лок снят), 4 — есть нарушения, 2 — ошибка.
"""

import argparse
import os
import subprocess
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from stage_lock import read_lock  # noqa: E402


def git(*args):
    return subprocess.run(['git', *args], capture_output=True, text=True, check=False).stdout


def lock_allows(rev, key):
    """Разрешал ли лок в этом коммите действие `key` (пустое значение = разрешено).

    Аудит читает лок **того коммита**, а не текущий: разрешение, записанное позже,
    задним числом нарушение не отменяет, а записанное в том же коммите — отменяет.
    """
    text = git('show', f'{rev}:docs/STAGE.lock')
    if not text.strip():
        return False
    value = None
    for line in text.splitlines():
        line = line.strip()
        if not line or line.startswith('#'):
            continue
        if line.startswith(key + '='):
            value = line.split('=', 1)[1].strip()
    return value == ''


def main():
    ap = argparse.ArgumentParser(description='Аудит лока этапа')
    ap.add_argument('--since', default=None, help='дата начала окна (по умолчанию из docs/STAGE.lock)')
    args = ap.parse_args()

    lock = read_lock()
    if not lock:
        print('лока нет — аудит не требуется')
        return 0
    if lock.get('checks', '').lower() not in ('off', 'false', 'no', '0'):
        print('лок снят (checks=on) — аудит не требуется')
        return 0
    since = args.since or lock.get('since', '')
    # Нарушения до установки лока (три релиза и четыре QA-отчёта 29–30.12) уже
    # зафиксированы в docs/PLAN.md: аудит считает только то, что случилось после.
    base = lock.get('audit_from', '')
    rng = f'{base}..HEAD' if base else f'--since={since} 00:00'
    def log_range(*extra):
        return git('log', *([rng] if base else [rng]), *extra)
    if not since:
        print('ОТКАЗ: в docs/STAGE.lock нет поля since', file=sys.stderr)
        return 2

    problems = []
    tags = [t for t in git('tag', '--list', '--sort=creatordate').split() if t]
    for tag in tags:
        if base:
            newer = git('rev-list', f'{base}..{tag}').strip()
            if not newer:
                continue
            if lock_allows(tag, 'release'):
                continue
            date = git('log', '-1', '--format=%ad', '--date=short', tag).strip()
            problems.append(f'тег {tag} создан {date} при активном локе')
        else:
            date = git('log', '-1', '--format=%ad', '--date=short', tag).strip()
            if date and date >= since:
                problems.append(f'тег {tag} создан {date} при активном локе (since {since})')

    qa_files = [f for f in log_range(
        '--diff-filter=A', '--name-only', '--format=', '--', 'docs/qa/',
    ).split() if f]
    for f in sorted(set(qa_files)):
        problems.append(f'добавлен QA-отчёт {f} при активном локе')

    cargos = ('app/Cargo.toml', 'core/Cargo.toml')
    commits = git('log', rng, '--format=%H', '--', *cargos).split()
    for sha in commits:
        if lock_allows(sha, 'version'):
            continue
        diff = git('show', '-U0', '--format=', sha, '--', *cargos)
        for cargo in cargos:
            if cargo not in diff:
                continue
            for line in diff.splitlines():
                if line.startswith('+version'):
                    problems.append(
                        f'подъём версии в {cargo} при активном локе ({sha[:7]}): {line[1:]}')
                    break

    if not problems:
        print(f'аудит лока этапа {lock.get("stage", "?")}: нарушений нет')
        return 0
    print(f'аудит лока этапа {lock.get("stage", "?")}: нарушений {len(problems)}', file=sys.stderr)
    for p in problems:
        print(f'  - {p}', file=sys.stderr)
    return 4


if __name__ == '__main__':
    sys.exit(main())
