"""Проверки сторожа диска: python3 scripts/test_disk_guard.py.

Сторож запускается как обычный скрипт на временных каталогах (логи агента, том /tmp,
каталог сборки подменяются переменными окружения), поэтому проверяется настоящее
поведение, а не копия логики.
"""

import os
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
SCRIPT = os.path.join(HERE, 'disk_guard.sh')


def touch(path, age_days):
    with open(path, 'w', encoding='utf-8') as f:
        f.write('x')
    ts = time.time() - age_days * 86400
    os.utime(path, (ts, ts))


def run(events_dir, tmp_dir, min_free_gb, extra_args=(), env_extra=None):
    env = dict(os.environ)
    env.pop('MIN_FREE_GB', None)
    env.update({
        'OH_BASH_EVENTS_DIR': events_dir,
        'OH_TMP_SCAN_DIR': tmp_dir,
        'CARGO_TARGET_DIR': os.path.join(tmp_dir, 'target'),
        'CARGO_HOME': os.path.join(tmp_dir, 'cargo'),
        'HOME': tmp_dir,
        'PERSIST_ROOT': os.path.join(tmp_dir, 'build'),
    })
    if min_free_gb is not None:
        env['MIN_FREE_GB'] = str(min_free_gb)
    env.update(env_extra or {})
    proc = subprocess.run(['bash', SCRIPT, *extra_args],
                          capture_output=True, text=True, env=env, timeout=180)
    return proc.returncode, proc.stdout + proc.stderr


def main():
    bad = []
    with tempfile.TemporaryDirectory() as root:
        events = os.path.join(root, 'bash_events')
        tmp_scan = os.path.join(root, 'tmp')
        os.makedirs(events)
        os.makedirs(tmp_scan)

        old_log = os.path.join(events, 'old_BashOutput')
        week_log = os.path.join(events, 'week_BashOutput')
        fresh_log = os.path.join(events, 'fresh_BashOutput')
        touch(old_log, 10)
        touch(week_log, 3)
        touch(fresh_log, 0)

        # 1. Порог по умолчанию — 8 ГБ (том общий с состоянием агент-сервера).
        code, out = run(events, tmp_scan, None, ['--check'])
        ok = code == 0 and 'нужно ≥ 8 ГБ' in out
        print(('OK   ' if ok else 'ПЛОХО') + ' порог по умолчанию 8 ГБ')
        ok or bad.append('порог по умолчанию 8 ГБ')

        # 2. Логи старше недели режутся всегда, даже когда места хватает.
        ok = (not os.path.exists(old_log)
              and os.path.exists(week_log) and os.path.exists(fresh_log)
              and 'удалено 1 файлов старше 7 дн.' in out)
        print(('OK   ' if ok else 'ПЛОХО') + ' старые bash-логи (10 дн.) удалены, 3-дневные целы')
        ok or bad.append('старые bash-логи удалены')

        # 3. --check при нехватке места: код 1, «МАЛО МЕСТА», свежие логи не тронуты.
        code, out = run(events, tmp_scan, 999999, ['--check'])
        ok = (code == 1 and 'МАЛО МЕСТА' in out and os.path.exists(week_log)
              and os.path.exists(fresh_log))
        print(('OK   ' if ok else 'ПЛОХО') + ' --check: код 1 при нехватке, логи не удаляются')
        ok or bad.append('--check при нехватке')

        # 4. Аварийная чистка: логи старше суток удаляются, свежие остаются.
        code, out = run(events, tmp_scan, 999999)
        ok = (not os.path.exists(week_log) and os.path.exists(fresh_log)
              and 'удалено 1 файлов старше 1 дн.' in out
              and 'ВСЁ ЕЩЁ МАЛО МЕСТА' in out and code == 1)
        print(('OK   ' if ok else 'ПЛОХО') + ' аварийная чистка: 3-дневные удалены, свежие целы')
        ok or bad.append('аварийная чистка логов')

        # 5. Аварийная чистка убирает старые *.log в /tmp, но не прочие файлы.
        old_dot_log = os.path.join(tmp_scan, 'apk_build.log')
        old_other = os.path.join(tmp_scan, 'important.bin')
        touch(old_dot_log, 2)
        touch(old_other, 2)
        run(events, tmp_scan, 999999)
        ok = not os.path.exists(old_dot_log) and os.path.exists(old_other)
        print(('OK   ' if ok else 'ПЛОХО') + ' старый *.log убран, прочий файл на месте')
        ok or bad.append('уборка /tmp')

        # 6. Нет каталога логов — сторож не падает и не считает это ошибкой.
        code, out = run(os.path.join(root, 'нет-такого'), tmp_scan, 1, ['--check'])
        ok = code == 0 and 'ОК: места достаточно' in out
        print(('OK   ' if ok else 'ПЛОХО') + ' без каталога логов работает')
        ok or bad.append('без каталога логов')

    if bad:
        print(f'провалено: {len(bad)} из 6')
        return 1
    print('все 6 проверок прошли')
    return 0


if __name__ == '__main__':
    sys.exit(main())
