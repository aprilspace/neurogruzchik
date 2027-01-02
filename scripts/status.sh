#!/usr/bin/env bash
# Одна команда для технадзора: строки состояния и код выхода.
#   0 — норма, 4 — нарушение лока, 5 — простой, 6 — APK отстаёт, 2 — ошибка проверки.
# Используется автоматизацией как единственное действие: «запусти и решай по коду».
set -uo pipefail
cd "$(dirname "$0")/.." || exit 2
STALL_MIN="${STALL_MIN:-25}"

sha_line=$(git log -1 --format='%h %s' 2>/dev/null) || { echo "ОШИБКА: git log не работает"; exit 2; }
age_min=$(python3 - <<'PY'
import subprocess, time
ts = subprocess.run(['git','log','-1','--format=%ct'], capture_output=True, text=True).stdout.strip()
print(int((time.time() - int(ts)) / 60) if ts else -1)
PY
)

if python3 scripts/test_stage_lock.py >/tmp/status_lock_tests.log 2>&1 &&
   python3 scripts/test_qa_sandbox.py >>/tmp/status_lock_tests.log 2>&1; then
  tests_line="все проверки лока прошли"
  tests_ok=1
else
  tests_line="ПРОВАЛ: $(tail -1 /tmp/status_lock_tests.log)"
  tests_ok=0
fi

python3 scripts/lock_audit.py >/tmp/status_audit.log 2>&1
audit_code=$?

stall="нет (${age_min} мин)"
[ "$age_min" -gt "$STALL_MIN" ] && stall="ДА (${age_min} мин без коммита)"

if [ "$tests_ok" -eq 0 ] || [ "$audit_code" -eq 4 ]; then
  verdict="нарушение"
  code=4
elif [ "$age_min" -gt "$STALL_MIN" ]; then
  verdict="простой"
  code=5
else
  verdict="норма"
  code=0
fi

# APK обязан соответствовать main: иначе владелец ставит сборку без свежих правок.
apk_line="ок"
if ! bash scripts/apk_drift.sh >/tmp/status_apk.log 2>&1; then
  apk_line="ОТСТАЁТ ($(grep -m1 'ОТСТАВАНИЕ' /tmp/status_apk.log || echo 'см. scripts/apk_drift.sh'))"
  [ "$code" -eq 0 ] && { verdict="APK отстаёт от main"; code=6; }
fi

echo "SHA: $sha_line"
echo "APK: $apk_line"
# Том рабочей копии общий с состоянием агент-сервера: его переполнение = чат 500.
# Сломанный сторож — это дефект инструмента, а не нарушение лока: код выхода не меняется.
free_gb=$(df -Pk "$(git rev-parse --show-toplevel)" 2>/dev/null | awk 'NR==2 {printf "%d", $4/1024/1024}')
disk_line="${free_gb:-?} ГБ свободно"
[ "${free_gb:-99}" -lt 8 ] && disk_line="${free_gb} ГБ — МАЛО: bash scripts/disk_guard.sh"
if python3 scripts/test_disk_guard.py >/tmp/status_disk_tests.log 2>&1; then
  guard_line="сторож проверен"
else
  guard_line="сторож СЛОМАН: $(tail -1 /tmp/status_disk_tests.log)"
fi
echo "ДИСК: $disk_line, $guard_line"
echo "ТЕСТЫ ЛОКА: $tests_line"
echo "АУДИТ: код $audit_code"
echo "ПРОСТОЙ: $stall"
echo "ВЕРДИКТ: $verdict"
[ "$code" -eq 4 ] && tail -5 /tmp/status_audit.log
exit "$code"
