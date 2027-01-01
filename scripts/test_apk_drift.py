#!/usr/bin/env python3
"""Проверка стража `scripts/apk_drift.sh`: он обязан ловить отставший APK.

Собираем временный git-репозиторий с копией стража и тремя раскладами:
  * после тега код не менялся — 0 (APK соответствует HEAD);
  * после тега изменился `app/src` — 1 (APK отстал);
  * после тега изменились только доки — 0 (APK пересобирать не нужно).

Инцидент 01.01.2027: v0.12.2 был выложен, правки 0.13.0 ушли в main, APK отстал и
никто этого не заметил.
"""

import os
import shutil
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
GUARD = os.path.join(ROOT, 'scripts', 'apk_drift.sh')


def git(repo, *args):
    return subprocess.run(['git', *args], cwd=repo, capture_output=True, text=True)


def run_guard(repo):
    return subprocess.run(['bash', os.path.join(repo, 'scripts', 'apk_drift.sh')],
                          cwd=repo, capture_output=True, text=True)


def commit(repo, path, text, message):
    full = os.path.join(repo, path)
    os.makedirs(os.path.dirname(full), exist_ok=True)
    with open(full, 'w', encoding='utf-8') as f:
        f.write(text)
    git(repo, 'add', '-A')
    git(repo, '-c', 'user.name=t', '-c', 'user.email=t@t', 'commit', '-qm', message)


def main():
    tmp = tempfile.mkdtemp(prefix='apk-drift-')
    try:
        os.makedirs(os.path.join(tmp, 'scripts'))
        shutil.copy(GUARD, os.path.join(tmp, 'scripts', 'apk_drift.sh'))
        git(tmp, 'init', '-q')
        commit(tmp, 'app/Cargo.toml', 'version = "0.13.0"\n', 'версия')
        commit(tmp, 'app/src/lib.rs', 'fn a() {}\n', 'код')
        git(tmp, 'tag', 'v0.13.0')

        r = run_guard(tmp)
        assert r.returncode == 0, f'после тега ничего не менялось, ждали 0: {r.returncode}\n{r.stdout}'
        assert 'OK' in r.stdout, r.stdout

        commit(tmp, 'app/src/lib.rs', 'fn a() { let b = 1; }\n', 'правка кода')
        r = run_guard(tmp)
        assert r.returncode == 1, f'правка кода без APK — ждали 1: {r.returncode}\n{r.stdout}'
        assert 'app/src/lib.rs' in r.stdout, f'страж не назвал файл: {r.stdout}'
        assert 'release_now.sh' in r.stdout, f'страж не подсказал команду: {r.stdout}'

        # Документы в APK не входят: их правка пересборки не требует.
        git(tmp, 'reset', '-q', '--hard', 'v0.13.0')
        commit(tmp, 'docs/PLAN.md', 'план\n', 'доки')
        r = run_guard(tmp)
        assert r.returncode == 0, f'правка доков — ждали 0: {r.returncode}\n{r.stdout}'

        # Версия поднята, тег старый — APK отстал, даже если код не менялся.
        commit(tmp, 'app/Cargo.toml', 'version = "0.13.1"\n', 'версия 0.13.1')
        r = run_guard(tmp)
        assert r.returncode == 1, f'версия без тега — ждали 1: {r.returncode}\n{r.stdout}'
        assert '0.13.1' in r.stdout, r.stdout
    finally:
        shutil.rmtree(tmp, ignore_errors=True)
    # Выкладка одной командой не должна упираться в собственный коммит: release_now
    # помечает шаг push, а push_main в этом режиме дрейф не проверяет.
    with open(os.path.join(ROOT, 'scripts', 'push_main.sh'), encoding='utf-8') as f:
        push = f.read()
    with open(os.path.join(ROOT, 'scripts', 'release_now.sh'), encoding='utf-8') as f:
        rel = f.read()
    assert 'NG_RELEASE_STEP:-0' in push, 'push_main не знает про режим выкладки'
    assert 'NG_RELEASE_STEP=1 bash scripts/push_main.sh' in rel, (
        'release_now не помечает push как шаг выкладки: релиз остановится на дрейфе'
    )
    print('страж APK: 4 расклада и режим выкладки проверены')
    return 0


if __name__ == '__main__':
    sys.exit(main())
