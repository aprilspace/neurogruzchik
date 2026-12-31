"""Проверки защёлки отметки в документах: python3 scripts/test_doc_gate.py."""

import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from doc_gate import missing_doc_updates  # noqa: E402

CASES = [
    ('код без документов — отказ', ['core/src/undo.rs'], True),
    ('код + PLAN — можно', ['core/src/undo.rs', 'docs/PLAN.md'], False),
    ('код + PROGRESS — можно', ['app/src/lib.rs', 'docs/PROGRESS.md'], False),
    ('код + CONTEXT — можно', ['app/src/lib.rs', 'docs/CONTEXT.md'], False),
    ('код + TASK — можно', ['app/src/lib.rs', 'docs/TASK.md'], False),
    ('только документы — можно', ['docs/PLAN.md'], False),
    ('только скрипты — можно', ['scripts/status.sh'], False),
    ('тесты кода без документов — отказ', ['app/src/ocr.rs', 'core/src/route.rs'], True),
    ('пустой список — можно', [], False),
    ('похожий путь, но не код — можно', ['app/src-old/x.rs'], False),
]


def main():
    bad = []
    for name, files, expect_refusal in CASES:
        got = missing_doc_updates(files) is not None
        ok = got == expect_refusal
        print(('OK   ' if ok else 'ПЛОХО') + ' ' + name)
        if not ok:
            bad.append(name)
    if bad:
        print(f'провалено: {len(bad)} из {len(CASES)}')
        return 1
    print(f'все {len(CASES)} проверок прошли')
    return 0


if __name__ == '__main__':
    sys.exit(main())
