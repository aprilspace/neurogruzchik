#!/usr/bin/env python3
"""Проверка ченжлога перед публикацией релиза.

Зачем: v0.19.0 и v0.20.0 ушли на GitHub с текстом от v0.16.0 («Главный экран:
навигация и вторая страница»), потому что `dist/RELEASE_NOTES.md` никто не обновил,
а публикация этого не замечала. Владелец читает именно это описание, поэтому
копипаст прошлого релиза — дефект, а не мелочь.

Что проверяется:
  1. файл существует и начинается с `# vX.Y.Z` текущего тега;
  2. текст отличается от того, что уходит в предыдущем теге;
  3. (подсказка, не отказ) если в тексте не упомянуто ни одно изменение из диапазона
     предыдущий тег..HEAD — печатается напоминание: список коммитов допишет
     release_notes_build.sh.

Запуск: python3 scripts/release_notes_check.py --tag v0.21.0
Код 0 — можно публиковать, иначе 1 и причина в stderr.
"""

import argparse
import os
import re
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DEFAULT_NOTES = 'dist/RELEASE_NOTES.md'


def git(*args, check=False):
    res = subprocess.run(['git', *args], cwd=ROOT, capture_output=True, text=True)
    if check and res.returncode != 0:
        raise SystemExit(f'git {" ".join(args)}: {res.stderr.strip()}')
    return res.stdout


def tags():
    out = git('tag', '--sort=-v:refname').split()
    return [t for t in out if re.fullmatch(r'v\d+\.\d+\.\d+', t)]


def previous_tag(tag):
    for t in tags():
        if t != tag:
            return t
    return None


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--tag', required=True)
    ap.add_argument('--notes', default=DEFAULT_NOTES)
    args = ap.parse_args()

    path = os.path.join(ROOT, args.notes)
    if not os.path.isfile(path):
        print(f'ОТКАЗ: нет ченжлога {args.notes}', file=sys.stderr)
        return 1

    body = open(path, encoding='utf-8').read()
    first = body.strip().splitlines()[0] if body.strip() else ''
    version = args.tag.lstrip('v')
    if not re.match(rf'^#\s*v?{re.escape(version)}\b', first):
        print(
            f'ОТКАЗ: первая строка ченжлога «{first}» не про {args.tag}. '
            f'Нужен заголовок вида «# {args.tag} — <этап>»: иначе в релиз уходит '
            'описание прошлой версии.',
            file=sys.stderr,
        )
        return 1

    prev = previous_tag(args.tag)
    if prev:
        old = subprocess.run(
            ['git', 'show', f'{prev}:{args.notes}'], cwd=ROOT, capture_output=True, text=True
        )
        if old.returncode == 0 and old.stdout.strip() == body.strip():
            print(
                f'ОТКАЗ: ченжлог {args.notes} побитово равен тексту {prev}. '
                'Опиши, что изменилось в этом релизе.',
                file=sys.stderr,
            )
            return 1

        log = git('log', '--format=%h %s', f'{prev}..HEAD')
        subjects = [line for line in log.splitlines() if line.strip()]
        if subjects:
            low = body.lower()
            hit = False
            for line in subjects:
                sha, _, subject = line.partition(' ')
                words = [w for w in re.split(r'\W+', subject.lower()) if len(w) > 5]
                if sha in low or (words and sum(w in low for w in words) >= 2):
                    hit = True
                    break
            if not hit:
                print(
                    f'подсказка: в тексте не упомянуто ни одно изменение из {prev}..HEAD '
                    f'({len(subjects)} коммитов); список коммитов допишется сам.'
                )

    print(f'OK: ченжлог {args.notes} про {args.tag} (предыдущий тег: {prev or "нет"})')
    return 0


if __name__ == '__main__':
    sys.exit(main())
