#!/usr/bin/env python3
"""Защёлка «шаг без отметки в документах не публикуется».

Если в пуше есть изменения кода (app/src/**, core/src/**), но нет ни одной правки
docs/PLAN.md, docs/PROGRESS.md, docs/CONTEXT.md или docs/TASK.md — пуш отклоняется.
Так «сделал и не записал» не проходит, а не «не рекомендуется».
"""

import argparse
import subprocess
import sys

PRODUCT_PREFIXES = ('app/src/', 'core/src/')
DOC_FILES = ('docs/PLAN.md', 'docs/PROGRESS.md', 'docs/CONTEXT.md', 'docs/TASK.md')


def missing_doc_updates(files):
    product = [f for f in files if f.startswith(PRODUCT_PREFIXES)]
    if not product:
        return None
    if any(f in DOC_FILES for f in files):
        return None
    return ('шаг без отметки в документах: изменён код ({}) и ни одного из {}'.format(
        ', '.join(product[:3]) + (' …' if len(product) > 3 else ''), ', '.join(DOC_FILES)))


def changed_files(rng):
    out = subprocess.run(['git', 'diff', '--name-only', rng],
                         capture_output=True, text=True, check=False).stdout
    return [l for l in out.splitlines() if l.strip()]


def main():
    ap = argparse.ArgumentParser(description='Защёлка отметки в документах')
    ap.add_argument('--range', default='origin/main..HEAD', help='диапазон git diff')
    ap.add_argument('--files', nargs='*', default=None, help='проверить готовый список файлов')
    a = ap.parse_args()
    files = a.files if a.files is not None else changed_files(a.range)
    reason = missing_doc_updates(files)
    if reason:
        print('ОТКАЗ: ' + reason, file=sys.stderr)
        print('Допиши строку: bash scripts/progress.sh "что сделано" '
              'и отметь пункт в docs/PLAN.md.', file=sys.stderr)
        return 6
    print(f'отметка в документах есть (файлов в диапазоне: {len(files)})')
    return 0


if __name__ == '__main__':
    sys.exit(main())
