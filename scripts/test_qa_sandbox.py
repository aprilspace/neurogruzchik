"""Проверки автогашения песочницы QA: python3 scripts/test_qa_sandbox.py.

Песочница гасится только после READY-отчёта: при NOT READY нужен повторный проход
в том же диалоге (docs/QA_PROCESS.md).
"""

import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from qa_cloud import maybe_stop_sandbox  # noqa: E402


class FakeApi:
    """Подменяет HTTP: пишет вызовы и отдаёт заданные ответы."""

    def __init__(self, sandbox_id='sb-1', status='RUNNING'):
        self.sandbox_id = sandbox_id
        self.status = status
        self.calls = []

    def __call__(self, method, path, body=None, timeout=120):
        self.calls.append((method, path))
        if method == 'GET' and path.startswith('/api/v1/app-conversations?ids='):
            return {
                'id': path.rsplit('=', 1)[-1],
                'sandbox_id': self.sandbox_id,
                'sandbox_status': self.status,
            }
        if method == 'DELETE' and path.startswith('/api/v1/sandboxes/'):
            return {'success': True}
        raise AssertionError(f'неожиданный запрос: {method} {path}')

    def deletes(self):
        return [c for c in self.calls if c[0] == 'DELETE']


CASES = [
    ('READY — песочница гасится', 'READY', 'conv-1', False, 'sb-1', True, 1),
    ('NOT READY — не гасится', 'NOT READY', 'conv-1', False, 'sb-1', False, 0),
    ('вердикт не распознан — не гасится', '', 'conv-1', False, 'sb-1', False, 0),
    ('--keep-sandbox — не гасится', 'READY', 'conv-1', True, 'sb-1', False, 0),
    ('песочницы уже нет — DELETE не нужен', 'READY', 'conv-1', False, '', False, 0),
]


def main() -> int:
    failed = 0
    for name, verdict_text, conv, keep, sandbox_id, want_ok, want_deletes in CASES:
        fake = FakeApi(sandbox_id=sandbox_id)
        got = maybe_stop_sandbox(verdict_text, conv, keep, api_fn=fake)
        ok = got is want_ok and len(fake.deletes()) == want_deletes
        if ok and want_deletes:
            ok = fake.deletes()[0][1] == f'/api/v1/sandboxes/{sandbox_id}'
        print(('ок   ' if ok else 'ОШИБКА ') + name)
        if not ok:
            failed += 1
            print(f'  получили: {got}, DELETE: {fake.deletes()}, ждали: {want_ok}/{want_deletes}')
    print(f'итог: {len(CASES) - failed} из {len(CASES)}')
    return 1 if failed else 0


if __name__ == '__main__':
    sys.exit(main())
