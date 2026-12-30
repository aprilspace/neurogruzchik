"""Проверки лока этапа: запускать `python3 scripts/test_stage_lock.py`."""

import os
import sys
import tempfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from stage_lock import blocked, read_lock  # noqa: E402

LOCK_ACTIVE = """stage=A
checks=off
qa=blocked
release=blocked
version=blocked
qa_report=blocked
"""
LOCK_INACTIVE = LOCK_ACTIVE.replace('checks=off', 'checks=on')


def with_lock(text):
    f = tempfile.NamedTemporaryFile('w', suffix='.lock', delete=False, encoding='utf-8')
    f.write(text)
    f.close()
    return f.name


def main():
    cases = []
    active = with_lock(LOCK_ACTIVE)
    inactive = with_lock(LOCK_INACTIVE)
    missing = os.path.join(tempfile.mkdtemp(), 'нет-лока')
    try:
        cases.append(('лок активен: релиз запрещён', blocked('release', active) is not None))
        cases.append(('лок активен: QA запрещён', blocked('qa', active) is not None))
        cases.append(('лок активен: версия запрещена', blocked('version', active) is not None))
        cases.append(('лок активен: QA-отчёт запрещён', blocked('qa_report', active) is not None))
        cases.append(('в причине назван этап', 'этапа A' in (blocked('release', active) or '')))
        cases.append(('checks=on: релиз разрешён', blocked('release', inactive) is None))
        cases.append(('checks=on: QA разрешён', blocked('qa', inactive) is None))
        cases.append(('файла лока нет — всё разрешено', blocked('release', missing) is None))
        cases.append(('разбор ключей', read_lock(active).get('stage') == 'A'))
    finally:
        os.unlink(active)
        os.unlink(inactive)
    bad = [name for name, ok in cases if not ok]
    for name, ok in cases:
        print(('OK   ' if ok else 'ПЛОХО') + ' ' + name)
    if bad:
        print(f'провалено: {len(bad)} из {len(cases)}')
        return 1
    print(f'все {len(cases)} проверок прошли')
    return 0


if __name__ == '__main__':
    sys.exit(main())
