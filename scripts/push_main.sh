#!/usr/bin/env bash
# Публикация этапа: push в main через PAT и проверка, что удалённый SHA совпал.
# Секрет берётся из OpenHandsCloudFreeDeepSeek и никуда не печатается.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 1

if [ -z "${OpenHandsCloudFreeDeepSeek:-}" ]; then
  echo "ОТКАЗ: нет секрета OpenHandsCloudFreeDeepSeek — push невозможен."
  echo "Причина обычно в том, что имя секрета не попало в текст команды: секрет"
  echo "экспортируется только при упоминании имени (AGENTS.md §0.2, инцидент 26.12.2026)."
  echo "Запускать так:"
  echo '  echo "PAT: ${OpenHandsCloudFreeDeepSeek:+есть}"; bash scripts/push_main.sh'
  echo "Проверить все способы: scripts/check_access.sh (AGENTS.md §0.2)."
  exit 1
fi

local_sha=$(git rev-parse HEAD)
if ! git -c credential.helper= \
        -c credential.helper='!f() { echo "username=aprilspace"; echo "password=$OpenHandsCloudFreeDeepSeek"; }; f' \
        push origin main; then
  echo "ОТКАЗ: push не прошёл. Диагностика: scripts/check_access.sh"
  exit 1
fi

remote_sha=$(git ls-remote origin main | awk '{print $1}')
if [ "$remote_sha" = "$local_sha" ]; then
  echo "OK: origin/main = $remote_sha (совпадает с локальным HEAD)"
  # Код приложения ушёл в main — APK обязан догнать его тем же шагом.
  # Внутри release_now дрейф ожидаем: APK собирается сразу после этого push.
  if [ "${NG_RELEASE_STEP:-0}" != "1" ] && ! bash scripts/apk_drift.sh; then
    echo "СТОП: main опередил выложенный APK. Шаг не закрыт, пока APK не выложен:"
    echo "  bash scripts/release_now.sh"
    exit 2
  fi
  exit 0
fi
echo "РАСХОЖДЕНИЕ: локально $local_sha, на GitHub $remote_sha — этап не опубликован."
exit 1
