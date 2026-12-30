#!/usr/bin/env python3
"""Запустить независимый QA в облачной сессии и корректно дождаться отчёта.

Зачем скрипт: QA-сессия кладёт итоговый отчёт внутрь вызова инструмента `finish`,
а НЕ отдельным сообщением. Ожидание «MessageEvent» приводит к бессмысленному
ожиданию уже завершённой сессии. Скрипт определяет завершение по событию
`ConversationStateUpdateEvent` с `key=execution_status`, достаёт отчёт из
`ObservationEvent` инструмента `finish` (запасной вариант — последнее сообщение),
проверяет `reviewed_sha` и вердикт и сохраняет файл в `docs/qa/`.

Пример:
  python3 scripts/qa_cloud.py --prompt-file .agent_tmp/qa_prompt.md \
      --title "QA раунд 3" --out docs/qa/v0.6.1-qa-3.md

Код возврата: 0 — отчёт получен и READY, 1 — получен и не READY, 2 — не удалось
получить отчёт (таймаут/ошибка сессии).
"""

import argparse
import json
import os
import re
import sys
import time
import urllib.error
import urllib.request

APP_HOST = os.environ.get('OPENHANDS_APP_HOST', 'https://app.all-hands.dev')
API_KEY = os.environ.get('OPENHANDS_API_KEY', '')
VERDICT_RE = re.compile(r'\b(NOT\s+READY|READY)\b', re.IGNORECASE)
DECLARED_RE = re.compile(r'reviewed_sha:\s*([0-9a-f]{7,40})', re.IGNORECASE)
FINISH_TOOLS = ('finish', 'FinishTool')


def api(method: str, path: str, body=None, timeout: int = 120):
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(
        APP_HOST + path, data=data, method=method,
        headers={
            'Authorization': 'Bearer ' + API_KEY,
            'Content-Type': 'application/json',
            'Accept': 'application/json',
        },
    )
    with urllib.request.urlopen(req, timeout=timeout) as r:
        raw = r.read()
    return json.loads(raw) if raw else {}


def start_conversation(title: str, prompt: str, repo: str, branch: str) -> str:
    body = {
        'title': title,
        'initial_message': {'content': [{'type': 'text', 'text': prompt}]},
        'selected_repository': repo,
        'selected_branch': branch,
    }
    data = api('POST', '/api/v1/app-conversations', body)
    return data['id']


def wait_ready(start_task_id: str, timeout: int = 600) -> dict:
    deadline = time.time() + timeout
    while time.time() < deadline:
        data = api('GET', f'/api/v1/app-conversations/start-tasks?ids={start_task_id}')
        item = data[0] if isinstance(data, list) else data
        status = item.get('status')
        if status == 'READY':
            return item
        if status in ('ERROR', 'FAILED', 'CANCELLED'):
            raise SystemExit(f'сессия QA не поднялась: {status} {item.get("detail")}')
        time.sleep(10)
    raise SystemExit('сессия QA не поднялась за отведённое время')


PAGE_LIMIT = 100


def events(conversation_id: str, want: int = 300) -> list:
    """Свежие события разговора (до `want`), постранично: API отдаёт не больше 100."""
    out, page_id, guard = [], '', 0
    while len(out) < want and guard < 10:
        guard += 1
        path = (
            f'/api/v1/conversation/{conversation_id}/events/search'
            f'?limit={PAGE_LIMIT}&sort_order=TIMESTAMP_DESC'
        )
        if page_id:
            path += f'&page_id={page_id}'
        data = api('GET', path)
        items = (data.get('items') if isinstance(data, dict) else data) or []
        if not items:
            break
        out.extend(items)
        page_id = (data.get('next_page_id') if isinstance(data, dict) else '') or ''
        if not page_id:
            break
    return out[:want]


def execution_status(items: list) -> str:
    for e in items:
        if e.get('kind') == 'ConversationStateUpdateEvent' and e.get('key') == 'execution_status':
            return str(e.get('value') or '')
    return ''


def extract_report(items: list) -> str:
    """Отчёт: содержимое `finish` (основной путь), иначе самое длинное сообщение."""
    best = ''
    for e in items:
        if e.get('tool_name') in FINISH_TOOLS:
            text = ''.join(
                c.get('text', '') or ''
                for c in (e.get('observation', {}) or {}).get('content', []) or []
            )
            if len(text) > len(best):
                best = text
    if best.strip():
        return best
    for e in items:
        text = ''.join(
            c.get('text', '') or '' for c in (e.get('llm_message', {}) or {}).get('content', []) or []
        )
        if len(text) > len(best):
            best = text
    return best


def conversation_sandbox(conversation_id: str, api_fn=None) -> str:
    """Идентификатор песочницы QA-диалога (пусто — песочницы уже нет)."""
    call = api_fn or api
    data = call('GET', f'/api/v1/app-conversations?ids={conversation_id}')
    item = data[0] if isinstance(data, list) else data
    if not isinstance(item, dict):
        return ''
    return str(item.get('sandbox_id') or '')


def stop_sandbox(sandbox_id: str, api_fn=None) -> bool:
    """Stop Sandbox: `DELETE /api/v1/sandboxes/{id}`. `pause` квоту не освобождает."""
    call = api_fn or api
    try:
        call('DELETE', f'/api/v1/sandboxes/{sandbox_id}')
        return True
    except (urllib.error.HTTPError, urllib.error.URLError, OSError) as exc:
        print(f'не удалось остановить песочницу {sandbox_id}: {exc}', file=sys.stderr)
        return False


def maybe_stop_sandbox(
    report_verdict: str, conversation_id: str, keep: bool = False, api_fn=None
) -> bool:
    """Гасит песочницу QA после отчёта. При NOT READY — нет: нужен повторный проход
    в том же диалоге (docs/QA_PROCESS.md, «Остановка песочницы QA»)."""
    if keep or report_verdict != 'READY' or not conversation_id:
        return False
    sandbox_id = conversation_sandbox(conversation_id, api_fn)
    if not sandbox_id:
        return False
    return stop_sandbox(sandbox_id, api_fn)


def verdict(text: str) -> str:
    head = '\n'.join([line for line in text.splitlines()[:40] if line.strip()][:20])
    if re.search(r'\bNOT\s+READY\b', head, re.IGNORECASE):
        return 'NOT READY'
    if re.search(r'\bREADY\b', head):
        return 'READY'
    return ''


def main() -> int:
    parser = argparse.ArgumentParser(description='QA в облачной сессии + ожидание отчёта')
    parser.add_argument('--prompt-file', required=True)
    parser.add_argument('--title', required=True)
    parser.add_argument('--repo', default='aprilspace/neurogruzchik')
    parser.add_argument('--branch', default='main')
    parser.add_argument('--out', default='', help='куда сохранить отчёт (docs/qa/...)')
    parser.add_argument('--start-task-id', default='', help='подключиться к уже запущенной сессии')
    parser.add_argument('--conversation-id', default='', help='подключиться к готовому разговору')
    parser.add_argument('--timeout', type=int, default=5400, help='сколько ждать завершения, с')
    parser.add_argument('--poll', type=int, default=30, help='интервал опроса, с')
    parser.add_argument('--sha', default='', help='точный SHA коммита для проверки (40 hex)')
    parser.add_argument(
        '--keep-sandbox',
        action='store_true',
        help='не гасить песочницу QA после READY-отчёта (по умолчанию гасится)',
    )
    args = parser.parse_args()

    if not API_KEY:
        print('нет OPENHANDS_API_KEY — облачную сессию не запустить', file=sys.stderr)
        return 2

    conversation_id = args.conversation_id
    if not conversation_id:
        start_id = args.start_task_id
        if not start_id:
            prompt = open(args.prompt_file, encoding='utf-8').read()
            if args.sha:
                if len(args.sha) != 40 or any(c not in '0123456789abcdef' for c in args.sha):
                    print('--sha должен быть 40 символов в нижнем регистре')
                    return 2
                # Сандбокс QA — отдельная копия репозитория (изоляция обеспечивается
                # самим сандбоксом), но коммит нужно зафиксировать явно.
                prompt = (
                    f'ПЕРВЫМ ДЕЙСТВИЕМ выполни в рабочей папке:\n'
                    f'  git fetch --depth 1 origin {args.sha} && git checkout -B qa-{args.sha[:8]} {args.sha}\n'
                    f'и подтверди в отчёте `git rev-parse HEAD` == {args.sha}.\n'
                    f'Ты работаешь в отдельном сандбоксе (клонированная копия репозитория), '
                    f'поэтому изоляция от рабочей папки разработчика обеспечена песочницей; '
                    f'worktree не требуется.\n\n'
                ) + prompt
            start_id = start_conversation(args.title, prompt, args.repo, args.branch)
            print(f'сессия QA запущена: start-task {start_id}', flush=True)
        conversation_id = wait_ready(start_id)['app_conversation_id']
        print(f'разговор QA: {conversation_id}', flush=True)

    deadline = time.time() + args.timeout
    last_note = ''
    while time.time() < deadline:
        items = events(conversation_id)
        status = execution_status(items)
        if status in ('finished', 'error', 'stuck', 'cancelled'):
            report = extract_report(items)
            if not report.strip():
                print(f'сессия завершилась ({status}), но отчёт не найден', file=sys.stderr)
                return 2
            declared = DECLARED_RE.search(report)
            v = verdict(report)
            if args.out:
                os.makedirs(os.path.dirname(args.out) or '.', exist_ok=True)
                open(args.out, 'w', encoding='utf-8').write(report.strip() + '\n')
                print(f'отчёт сохранён: {args.out}')
            print(f'состояние: {status}')
            print(f'reviewed_sha: {declared.group(1) if declared else "не указан"}')
            print(f'вердикт: {v or "не распознан"}')
            if maybe_stop_sandbox(v, conversation_id, args.keep_sandbox):
                print('песочница QA остановлена (Stop Sandbox), квота освобождена')
            return 0 if v == 'READY' else 1
        note = f'состояние: {status or "работает"}'
        if note != last_note:
            print(note, flush=True)
            last_note = note
        time.sleep(args.poll)
    print('истекло время ожидания отчёта QA', file=sys.stderr)
    return 2


if __name__ == '__main__':
    sys.exit(main())
