#!/usr/bin/env python3
"""Привод ночной работы: очередь, сторож простоя, утренний отчёт.

Режимы:
  --status   состояние очереди и простоя; дописывает docs/NIGHT_REPORT.md
  --report   утренний отчёт (очередь, коммиты за ночь, нарушения лока)
  --spawn    поднять сессию на верхнем незакрытом пункте docs/QUEUE.md

Ночью пункты берутся только из очереди: выбирать тему агенту нельзя, это и дало
три релиза и три QA вместо плана. Релиз, QA, теги и версия закрыты локом этапа.
"""

import argparse
import os
import re
import subprocess
import sys
import time

REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), '..'))
QUEUE = os.path.join(REPO, 'docs', 'QUEUE.md')
REPORT = os.path.join(REPO, 'docs', 'NIGHT_REPORT.md')
STALL_MIN = 25


def git(*args):
    return subprocess.run(['git', *args], capture_output=True, text=True, check=False, cwd=REPO).stdout


def queue_items():
    """Строки таблицы очереди: (номер, пункт, готово_когда, состояние)."""
    items = []
    try:
        with open(QUEUE, encoding='utf-8') as f:
            for line in f:
                if not line.startswith('| '):
                    continue
                cells = [c.strip() for c in line.strip().strip('|').split('|')]
                if len(cells) < 4 or not cells[0].isdigit():
                    continue
                items.append(tuple(cells[:4]))
    except OSError:
        pass
    return items


def next_item():
    for num, what, done_when, state in queue_items():
        if state.startswith(('закрыто', 'готово', 'сделано')):
            continue
        return num, what, done_when, state
    return None


def last_commit_age_min():
    ts = git('log', '-1', '--format=%ct').strip()
    if not ts:
        return None
    return (time.time() - int(ts)) / 60.0


def last_progress_age_min():
    try:
        with open(os.path.join(REPO, 'docs', 'PROGRESS.md'), encoding='utf-8') as f:
            rows = [l for l in f if re.match(r'\| \d\d-\d\d \d\d:\d\d', l)]
    except OSError:
        return None
    if not rows:
        return None
    ts = git('log', '-1', '--format=%ct', '--', 'docs/PROGRESS.md').strip()
    return (time.time() - int(ts)) / 60.0 if ts else None


def lock_violations():
    out = subprocess.run([sys.executable, os.path.join(REPO, 'scripts', 'lock_audit.py')],
                         capture_output=True, text=True, cwd=REPO)
    return out.returncode, (out.stdout + out.stderr).strip()


def commits_since(hours):
    return [l for l in git('log', f'--since={hours} hours ago', '--format=%h %ad %s',
                           '--date=format:%H:%M').splitlines() if l]


def status():
    item = next_item()
    age = last_commit_age_min()
    prog = last_progress_age_min()
    lines = [f'состояние на {time.strftime("%d-%m %H:%M")}']
    if item:
        lines.append(f'верхний пункт очереди: {item[0]}. {item[1]} — {item[3]}')
    else:
        lines.append('очередь закрыта')
    lines.append(f'последний коммит: {age:.0f} мин назад' if age is not None else 'коммитов нет')
    if prog is not None:
        lines.append(f'последняя запись в PROGRESS: {prog:.0f} мин назад')
    if age is not None and age > STALL_MIN:
        lines.append(f'ПРОСТОЙ: коммитов нет дольше {STALL_MIN} мин — шаг считается проваленным')
    text = '\n'.join(lines)
    print(text)
    with open(REPORT, 'a', encoding='utf-8') as f:
        f.write(f'\n## {time.strftime("%d-%m %H:%M")}\n\n{text}\n')
    return 1 if (age is not None and age > STALL_MIN) else 0


def report(hours=10):
    item = next_item()
    code, violations = lock_violations()
    parts = [f'# Ночной отчёт за {hours} ч', '', f'Сформирован {time.strftime("%d-%m %H:%M")}', '']
    parts.append('## Очередь')
    for num, what, done_when, state in queue_items():
        parts.append(f'- {num}. {what} — {state}')
    if item:
        parts.append(f'\nСледующий пункт: {item[0]}. {item[1]}')
    parts.append('\n## Коммиты')
    commits = commits_since(hours)
    parts.extend(f'- {c}' for c in commits) if commits else parts.append('- нет')
    parts.append('\n## Лок этапа')
    parts.append(f'- `lock_audit.py` код {code}')
    for line in violations.splitlines():
        parts.append(f'  {line}')
    text = '\n'.join(parts) + '\n'
    with open(REPORT, 'w', encoding='utf-8') as f:
        f.write(text)
    print(text)
    return 0


def spawn():
    item = next_item()
    if not item:
        print('очередь закрыта — поднимать нечего')
        return 0
    sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
    from qa_launch import apply_llm, create_conversation, lookup_llm, resolve_base, resolve_key

    class Args:
        repo = REPO
        base_url = None
        api_key_env = None
        llm_from_conversation = None
        conversations_dir = None

    args = Args()
    key = resolve_key(args)
    base = resolve_base(args, key)
    llm = lookup_llm(args, base, key)
    prompt = (
        f'Ночная смена. Возьми пункт {item[0]} из docs/QUEUE.md: {item[1]}.\n'
        f'Готово, когда: {item[2]}.\n'
        'Работай по циклу: изменение -> тесты -> коммит -> строка в docs/PROGRESS.md '
        '(bash scripts/progress.sh "..."): не реже раза в 20 минут.\n'
        'Запрещено: релиз, QA, теги, подъём версии, правки docs/PLAN.md и docs/CONTEXT.md '
        'без просьбы (держится docs/STAGE.lock). Не расширяй тему: закончил пункт — стоп и отчёт.\n'
        'Если пункт не проходит проверку — пометь его «заблокирован» в очереди и остановись.'
    )
    payload = {'title': f'ночь: {item[0]}. {item[1][:40]}',
               'initial_user_msg': prompt, 'agent': {'tools': [{'name': 'terminal', 'params': {}},
                                                                {'name': 'file_editor', 'params': {}},
                                                                {'name': 'task_tracker', 'params': {}}]}}
    if llm:
        apply_llm(payload['agent'], llm)
    conv = create_conversation(base, key, payload)
    cid = conv.get('conversation_id') or conv.get('id')
    print(f'поднята сессия {cid} на пункте {item[0]}: {item[1]}')
    with open(REPORT, 'a', encoding='utf-8') as f:
        f.write(f'\n## {time.strftime("%d-%m %H:%M")} сессия\n\n- пункт {item[0]}: {item[1]}\n- conversation: {cid}\n')
    return 0


def main():
    ap = argparse.ArgumentParser(description='Ночной привод')
    ap.add_argument('--status', action='store_true')
    ap.add_argument('--report', action='store_true')
    ap.add_argument('--spawn', action='store_true')
    ap.add_argument('--hours', type=int, default=10)
    a = ap.parse_args()
    if a.status:
        return status()
    if a.report:
        return report(a.hours)
    if a.spawn:
        return spawn()
    ap.print_help()
    return 2


if __name__ == '__main__':
    sys.exit(main())
