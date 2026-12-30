#!/usr/bin/env python3
"""Лок этапа: один источник правды для запретов QA, релиза и подъёма версии.

Файл `docs/STAGE.lock` — обычный набор `ключ=значение`. Пока он существует и в нём
`checks=off`, запрещены: запуск QA, публикация релиза, подъём версии и коммит
QA-отчётов. Так решение владельца «этап A одним проходом без проверок по ходу»
проверяется скриптами, а не памятью агента (AGENTS.md, «Лок этапа»).

Коды выхода:
  0 — действие разрешено (лока нет либо нужный запрет снят)
  3 — действие запрещено локом (qa/release/version/qa_report)
  2 — ошибка вызова
"""

import argparse
import os
import subprocess
import sys

LOCK = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'docs', 'STAGE.lock')
KEYS = ('qa', 'release', 'version', 'qa_report')


def read_lock(path=LOCK):
    if not os.path.exists(path):
        return {}
    data = {}
    with open(path, encoding='utf-8') as f:
        for line in f:
            line = line.strip()
            if not line or line.startswith('#') or '=' not in line:
                continue
            k, v = line.split('=', 1)
            data[k.strip()] = v.strip()
    return data


def blocked(what, path=LOCK):
    """Возвращает причину запрета или None, если действие разрешено."""
    lock = read_lock(path)
    if not lock:
        return None
    if lock.get('checks', '').lower() not in ('off', 'false', 'no', '0'):
        return None
    if lock.get(what, '').lower() in ('blocked', 'off', 'false', 'no', '0'):
        stage = lock.get('stage', '?')
        owner = lock.get('owner', 'владелец')
        return (
            f"заблокировано локом этапа {stage} (docs/STAGE.lock; снимает {owner}): "
            f"этап идёт одним проходом без проверок по ходу, проверки — один финальный проход"
        )
    return None


TESTS_MAX_AGE_S = 30 * 60


def stamp_path():
    git_dir = subprocess.run(
        ['git', 'rev-parse', '--git-dir'], capture_output=True, text=True, check=False
    ).stdout.strip() or '.git'
    return os.path.join(git_dir, 'tests_ok_stamp')


def fresh_tests_stamp(path=None, max_age=TESTS_MAX_AGE_S):
    """Отметка об успешном прогоне тестов не старше `max_age` секунд."""
    import time

    path = path or stamp_path()
    try:
        with open(path, encoding='utf-8') as f:
            ts = int(f.read().strip())
    except (OSError, ValueError):
        return False
    return 0 <= (time.time() - ts) <= max_age


def needs_tests(files, lock_path=LOCK, stamp=None, max_age=TESTS_MAX_AGE_S):
    """При снятом локе (checks=on) коммит кода требует свежего прогона тестов."""
    lock = read_lock(lock_path)
    if lock and lock.get('checks', '').lower() in ('off', 'false', 'no', '0'):
        return None
    product = [f for f in files if f.startswith(('app/src/', 'core/src/'))]
    if not product:
        return None
    if fresh_tests_stamp(stamp, max_age):
        return None
    return 'нужен свежий прогон тестов: bash scripts/test_stamp.sh (отметка старше 30 минут или её нет)'


def staged_violations():
    """Нарушения лока в уже подготовленных к коммиту файлах."""
    files = subprocess.run(
        ['git', 'diff', '--cached', '--name-only', '--diff-filter=ACMR'],
        capture_output=True, text=True, check=False,
    ).stdout.split()
    out = []
    reason = blocked('qa_report')
    if reason:
        for f in files:
            if f.startswith('docs/qa/'):
                out.append(f'{f}: QA-отчёт запрещён — {reason}')
    reason = blocked('version')
    if reason:
        diff = subprocess.run(
            ['git', 'diff', '--cached', '-U0', '--', 'app/Cargo.toml', 'core/Cargo.toml'],
            capture_output=True, text=True, check=False,
        ).stdout
        for line in diff.splitlines():
            if line.startswith('+') and not line.startswith('+++') and line.startswith('+version'):
                out.append(f'подъём версии запрещён — {reason}')
                break
    need = needs_tests(files)
    if need:
        out.append(need)
    return out


def main(argv=None):
    ap = argparse.ArgumentParser(description='Проверка лока этапа')
    ap.add_argument('--lock', default=LOCK, help='путь к файлу лока (для тестов)')
    ap.add_argument('--quiet', action='store_true')
    ap.add_argument('--staged', action='store_true', help='проверить подготовленные файлы (pre-commit)')
    ap.add_argument('--check', choices=KEYS, help='что проверяем')
    args, _ = ap.parse_known_args(argv)
    if args.staged:
        bad = staged_violations()
        for b in bad:
            print(f'ОТКАЗ: {b}', file=sys.stderr)
        return 3 if bad else 0
    if not args.check:
        ap.error('нужен --check или --staged')
    reason = blocked(args.check, args.lock)
    if reason is None:
        if not args.quiet:
            print(f'OK: {args.check} разрешено (лока нет)')
        return 0
    if not args.quiet:
        print(f'ОТКАЗ: {reason}', file=sys.stderr)
    return 3


if __name__ == '__main__':
    sys.exit(main())
