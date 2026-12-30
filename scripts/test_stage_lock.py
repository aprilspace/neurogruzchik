"""Проверки лока этапа: запускать `python3 scripts/test_stage_lock.py`."""

import os
import sys
import tempfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from stage_lock import blocked, fresh_tests_stamp, needs_tests, read_lock  # noqa: E402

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

        stamp = with_lock('')
        fresh = with_lock('')
        with open(stamp, 'w', encoding='utf-8') as f:
            f.write(str(int(__import__('time').time())))
        with open(fresh, 'w', encoding='utf-8') as f:
            f.write('1')
        product = ['core/src/undo.rs']
        cases.append(('лок активен: тесты не требуются', needs_tests(product, active, stamp) is None))
        none_stamp = os.path.join(tempfile.mkdtemp(), 'нет-отметки')
        cases.append(('checks=on без отметки: тесты нужны', needs_tests(product, inactive, none_stamp) is not None))
        cases.append(('checks=on со свежей отметкой: не нужны', needs_tests(product, inactive, stamp) is None))
        cases.append(('старая отметка не считается', fresh_tests_stamp(fresh, max_age=1) is False))
        cases.append(('docs-коммит не требует тестов', needs_tests(['docs/PLAN.md'], inactive, stamp) is None))
        os.unlink(stamp)
        os.unlink(fresh)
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
