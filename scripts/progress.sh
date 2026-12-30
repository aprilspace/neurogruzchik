#!/usr/bin/env bash
# Запись шага в docs/PROGRESS.md: время по Челябинску (UTC+5), SHA, что сделано.
# Нужен, чтобы простой и мелкие шаги были видны снаружи: строка на каждый шаг.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 1
[ $# -ge 1 ] || { echo "usage: bash scripts/progress.sh \"что сделано\"" >&2; exit 2; }
ts=$(TZ=Asia/Yekaterinburg date '+%m-%d %H:%M')
sha=$(git rev-parse --short HEAD)
printf '| %s | `%s` | %s |\n' "$ts" "$sha" "$*" >> docs/PROGRESS.md
tail -1 docs/PROGRESS.md
