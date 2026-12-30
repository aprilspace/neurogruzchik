#!/usr/bin/env python3
"""Защита релиза: релиз публикуется только при наличии независимого QA-отчёта.

Правило процесса (AGENTS.md): QA выполняет отдельная сессия в изолированном
worktree, отчёт лежит в docs/qa/. Разработчик не имеет права писать QA-отчёт за
неё и не может обойти эту проверку: она стоит и в CI, и локально.

Использование:
  python3 scripts/release_guard.py --tag v0.6.1          # SHA = git rev-parse HEAD
  python3 scripts/release_guard.py --tag v0.6.1 --sha 8bbdadd
  python3 scripts/release_guard.py --tag v0.6.1 --report docs/qa/v0.6.1-qa-1.md

Код возврата 0 — отчёт найден и начинается с READY; иначе 1 с объяснением.
"""

import argparse
import glob
import os
import re
import subprocess
import sys

READY_RE = re.compile(r'\bREADY\b')
DECLARED_RE = re.compile(r'reviewed_sha:\s*([0-9a-f]{7,40})', re.IGNORECASE)
FULL_SHA_RE = re.compile(r'\b[0-9a-f]{40}\b', re.IGNORECASE)
NOT_READY_RE = re.compile(r'\bNOT\s+READY\b', re.IGNORECASE)


def git_head() -> str:
    try:
        out = subprocess.run(
            ['git', 'rev-parse', 'HEAD'], capture_output=True, text=True, check=True
        )
        return out.stdout.strip()
    except Exception:
        return ''


def first_lines(text: str, count: int = 25) -> list:
    return [line.strip() for line in text.splitlines()[:count]]


# Явное поле вердикта: строка вида `verdict: READY` / `verdict: NOT READY`.
VERDICT_FIELD_RE = re.compile(r'^\s*verdict\s*:\s*(?P<v>.+?)\s*$', re.IGNORECASE)


def verdict(text: str) -> str:
    """READY / NOT READY / пусто — по явному полю `verdict:`.

    Опираться на «первые N строк» нельзя: отчёт в шапке законно упоминает прошлые
    раунды («раунд 4, NOT READY»), и поиск по подстроке переворачивал вердикт
    проверенного отчёта (v0.7.2, раунд 5). Поле `verdict:` однозначно; запасной
    вариант — первые пять непустых строк, если поля нет.
    """
    for line in first_lines(text, 40):
        m = VERDICT_FIELD_RE.match(line)
        if m:
            value = m.group('v')
            if NOT_READY_RE.search(value):
                return 'NOT READY'
            if READY_RE.search(value):
                return 'READY'
            return ''
    head = [line for line in first_lines(text, 10) if line][:5]
    for line in head:
        if NOT_READY_RE.search(line):
            return 'NOT READY'
    for line in head:
        if READY_RE.search(line):
            return 'READY'
    return ''


def declared_shas(text: str) -> list:
    """SHA, к которым относится отчёт: явное поле `reviewed_sha:` и 40-символьные SHA в шапке."""
    shas = [m.lower() for m in DECLARED_RE.findall(text)]
    if shas:
        return shas
    head = '\n'.join(text.splitlines()[:30])
    return [m.lower() for m in FULL_SHA_RE.findall(head)]


def is_same_or_ancestor(sha: str, commit: str) -> bool:
    """Отчёт должен относиться к проверенному коммиту-предку релизного.

    Иначе правило невыполнимо: коммит, содержащий отчёт, всегда новее проверенного SHA,
    и точное совпадение с релизным SHA невозможно.
    """
    if not sha or not commit:
        return False
    if commit.startswith(sha) or sha.startswith(commit):
        return True
    try:
        subprocess.run(
            ['git', 'merge-base', '--is-ancestor', sha, commit],
            capture_output=True, check=True,
        )
        return True
    except Exception:
        return False


PROTECTED_PATHS = ['app', 'core', 'proto', '.github']


def product_code_unchanged(reviewed: str, commit: str) -> bool:
    """После проверки QA код продукта меняться не должен: отчёт для старого кода
    не подтверждает новый. Документация и скрипты процесса — можно."""
    if commit.startswith(reviewed) or reviewed.startswith(commit):
        return True
    try:
        out = subprocess.run(
            ['git', 'diff', '--name-only', reviewed, commit, '--', *PROTECTED_PATHS],
            capture_output=True, text=True, check=True,
        )
    except Exception:
        return False
    return out.stdout.strip() == ''


def check_report(text: str, commit: str):
    """(подходит ли отчёт, причина отказа)."""
    if not commit:
        return True, ''
    shas = declared_shas(text)
    if not shas:
        return False, 'SHA не указан'
    for sha in shas:
        if not is_same_or_ancestor(sha, commit):
            continue
        if product_code_unchanged(sha, commit):
            return True, ''
        return False, f'код менялся после QA ({sha[:7]})'
    return False, 'reviewed_sha не относится к этому коммиту'


def report_matches(text: str, commit: str) -> bool:
    return check_report(text, commit)[0]


def owner_approval(path: str, tag: str):
    """Решение владельца о релизе без независимого QA (owner_approved: <тег>).

    Единственный законный путь обойти требование READY: файл решения лежит в
    репозитории, привязан к тегу и содержит формулировку владельца. Молчаливого
    флага «пропустить QA» нет — без файла и без строки с тегом guard отказывает.
    """
    if not tag:
        return False, 'нужен --tag: решение владельца привязано к тегу'
    if not os.path.exists(path):
        return False, f'нет файла решения владельца {path}'
    try:
        text = open(path, encoding='utf-8').read()
    except OSError as e:
        return False, f'{path}: {e}'
    if f'owner_approved: {tag}' not in text:
        return False, f'в {path} нет строки `owner_approved: {tag}`'
    return True, ''


def main() -> int:
    parser = argparse.ArgumentParser(description='Проверить QA-отчёт перед релизом')
    parser.add_argument('--tag', default='', help='релизный тег, например v0.6.1')
    parser.add_argument('--sha', default='', help='коммит релиза (по умолчанию HEAD)')
    parser.add_argument('--report', default='', help='конкретный файл отчёта')
    parser.add_argument('--dir', default='docs/qa', help='папка с отчётами QA')
    parser.add_argument('--owner-approved', default='',
                        help='файл решения владельца о релизе без QA (owner_approved: <тег>)')
    args = parser.parse_args()

    sha = args.sha or git_head()
    if args.owner_approved:
        ok, why = owner_approval(args.owner_approved, args.tag)
        if ok:
            print(f'ВНИМАНИЕ: релиз {args.tag} идёт БЕЗ независимого QA по решению '
                  f'владельца ({args.owner_approved}) — это не проверенный релиз')
            return 0
        print(f'ОТКАЗ: {why}', file=sys.stderr)
        return 1
    paths = [args.report] if args.report else sorted(glob.glob(os.path.join(args.dir, '*.md')))
    if not paths:
        print(f'ОТКАЗ: нет ни одного QA-отчёта в {args.dir}/', file=sys.stderr)
        print('QA делает отдельная сессия: python3 scripts/qa_launch.py --sha '
              f'{sha} --prompt-file <промпт>.', file=sys.stderr)
        return 1

    ready, found, not_ready = [], [], []
    for path in paths:
        try:
            text = open(path, encoding='utf-8').read()
        except OSError:
            continue
        ok, why = check_report(text, sha)
        if not ok:
            if declared_shas(text):
                not_ready.append((path, why))
            continue
        found.append(path)
        v = verdict(text)
        (ready if v == 'READY' else not_ready).append((path, v or 'вердикт не найден'))

    if ready:
        print(f'OK: независимый QA подтвердил READY для {sha[:7]} — {ready[-1][0]}')
        return 0

    print(f'ОТКАЗ: для коммита {sha[:7]} нет QA-отчёта с вердиктом READY.', file=sys.stderr)
    print('  Отчёт принимается, если его reviewed_sha — этот коммит или его предок.', file=sys.stderr)
    if not_ready:
        for path, v in not_ready:
            print(f'  {path}: {v}', file=sys.stderr)
    elif found:
        for path in found:
            print(f'  {path}: SHA упомянут, но вердикт не распознан', file=sys.stderr)
    else:
        print(f'  в {args.dir}/ нет отчёта, чей reviewed_sha относится к {sha[:7]}', file=sys.stderr)
    if args.tag:
        print(f'  релиз {args.tag} публиковать нельзя до READY от независимого QA.',
              file=sys.stderr)
    print('  Запуск QA: python3 scripts/qa_launch.py --sha '
          f'{sha} --prompt-file <промпт>.', file=sys.stderr)
    return 1


if __name__ == '__main__':
    sys.exit(main())
