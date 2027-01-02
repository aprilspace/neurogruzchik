#!/usr/bin/env bash
# Страж правила 13: правка интерфейса не выходит без свежей склейки «эталон / было / стало».
#
# Отказ (код 1), если:
#   - файлы интерфейса изменены и не закоммичены;
#   - склейка закоммичена раньше последней правки интерфейса (то есть снята до неё).
# Обход — NG_SKIP_COLLAGE=1 (пишется в отчёт с причиной).
#
# Использование: bash scripts/collage_guard.sh [каталог репозитория]
set -uo pipefail
cd "${1:-$(dirname "$0")/..}" || exit 1

UI_PATHS="glass app/ui tools/preview"
COLLAGE="docs/screens/preview/dock-compare.png"

[ -n "${NG_SKIP_COLLAGE:-}" ] && exit 0

if [ -n "$(git status --porcelain -- $UI_PATHS)" ]; then
  echo "ОТКАЗ: правки интерфейса не закоммичены вместе со склейкой."
  echo "Запусти python3 scripts/dock_match.py и закоммить его результат."
  exit 1
fi

ui_ts=$(git log -1 --format=%ct -- $UI_PATHS 2>/dev/null)
collage_ts=$(git log -1 --format=%ct -- "$COLLAGE" 2>/dev/null)
if [ -n "$ui_ts" ] && [ -n "$collage_ts" ] && [ "$collage_ts" -lt "$ui_ts" ]; then
  echo "ОТКАЗ: склейка снята до последней правки интерфейса."
  echo "Последняя правка интерфейса: $(git log -1 --format='%h %ad' --date=short -- $UI_PATHS)"
  echo "Склейка: $(git log -1 --format='%h %ad' --date=short -- "$COLLAGE")"
  echo "Запусти python3 scripts/dock_match.py и закоммить результат."
  exit 1
fi
exit 0
