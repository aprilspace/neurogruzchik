"""Проверки сторожа диска: python3 scripts/test_disk_guard.py.

Сторож запускается как обычный скрипт на временных каталогах: рабочая копия, том /tmp,
каталог сборки и логи агента подменяются переменными окружения. Поэтому проверяется
настоящее поведение, а не копия логики, и прогон не зависит от свободного места
на машине: заполненный том не должен выглядеть как сломанный сторож.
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


def run(root, min_free_gb, extra_args=()):
    env = dict(os.environ)
    env.pop('MIN_FREE_GB', None)
    env.update({
        'OH_BASH_EVENTS_DIR': os.path.join(root, 'bash_events'),
        'OH_TMP_SCAN_DIR': os.path.join(root, 'tmp'),
        'OH_REPO_DIR': os.path.join(root, 'repo'),
        'CARGO_TARGET_DIR': os.path.join(root, 'tmp', 'target'),
        'CARGO_HOME': os.path.join(root, 'tmp', 'cargo'),
        'HOME': os.path.join(root, 'tmp'),
        'PERSIST_ROOT': os.path.join(root, 'tmp', 'build'),
    })
    if min_free_gb is not None:
        env['MIN_FREE_GB'] = str(min_free_gb)
    proc = subprocess.run(['bash', SCRIPT, *extra_args],
                          capture_output=True, text=True, env=env, timeout=180)
    return proc.returncode, proc.stdout + proc.stderr


def main():
    bad = []
    with tempfile.TemporaryDirectory() as root:
        events = os.path.join(root, 'bash_events')
        tmp_scan = os.path.join(root, 'tmp')
        repo = os.path.join(root, 'repo')
        for d in (events, tmp_scan, repo):
            os.makedirs(d)

        old_log = os.path.join(events, 'old_BashOutput')
        week_log = os.path.join(events, 'week_BashOutput')
        fresh_log = os.path.join(events, 'fresh_BashOutput')
        touch(old_log, 10)
        touch(week_log, 3)
        touch(fresh_log, 0)

        # 1. Порог по умолчанию — 8 ГБ. Код 0 или 1: свободное место на машине не наше дело.
        code, out = run(root, None, ['--check'])
        ok = 'нужно ≥ 8 ГБ' in out and code in (0, 1)
        print(('OK   ' if ok else 'ПЛОХО') + ' порог по умолчанию 8 ГБ, прогон не падает')
        ok or bad.append('порог по умолчанию 8 ГБ')

        # 2. Логи старше недели режутся всегда, даже когда места хватает.
        ok = (not os.path.exists(old_log)
              and os.path.exists(week_log) and os.path.exists(fresh_log)
              and 'удалено 1 файлов старше 7 дн.' in out)
        print(('OK   ' if ok else 'ПЛОХО') + ' старые bash-логи (10 дн.) удалены, 3-дневные целы')
        ok or bad.append('старые bash-логи удалены')

        # 3. --check при нехватке места: код 1, «МАЛО МЕСТА», свежие логи не тронуты.
        code, out = run(root, 999999, ['--check'])
        ok = (code == 1 and 'МАЛО МЕСТА' in out and os.path.exists(week_log)
              and os.path.exists(fresh_log))
        print(('OK   ' if ok else 'ПЛОХО') + ' --check: код 1 при нехватке, логи не удаляются')
        ok or bad.append('--check при нехватке')

        # 4. Аварийная чистка: логи старше суток удаляются, свежие остаются.
        code, out = run(root, 999999)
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
        run(root, 999999)
        ok = not os.path.exists(old_dot_log) and os.path.exists(old_other)
        print(('OK   ' if ok else 'ПЛОХО') + ' старый *.log убран, прочий файл на месте')
        ok or bad.append('уборка /tmp')

        # 6. Сторож работает только в подменённой рабочей копии: target/ в ней удаляется,
        #    соседний файл цел, настоящая копия не участвует (в выводе путь подмены).
        stray = os.path.join(repo, 'sub', 'target')
        os.makedirs(stray)
        neighbour = os.path.join(repo, 'Cargo.toml')
        touch(neighbour, 0)
        code, out = run(root, 999999)
        ok = (not os.path.exists(stray) and os.path.exists(neighbour) and repo in out)
        print(('OK   ' if ok else 'ПЛОХО') + ' чужой target/ удалён только в подменённой копии')
        ok or bad.append('границы рабочей копии')

        # 7. Места достаточно: код 0 и понятный вердикт; без каталога логов не падает.
        code, out = run(root, 0, ['--check'])
        ok = code == 0 and 'ОК: места достаточно' in out
        print(('OK   ' if ok else 'ПЛОХО') + ' при достатке места код 0 и «ОК»')
        ok or bad.append('достаток места')

    if bad:
        print(f'провалено: {len(bad)} из 7')
        return 1
    print('все 7 проверок прошли')
    return 0


if __name__ == '__main__':
    sys.exit(main())
