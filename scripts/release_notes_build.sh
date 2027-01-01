#!/usr/bin/env bash
# Текст релиза = ручная часть (dist/RELEASE_NOTES.md) + автоматический список коммитов
# от предыдущего тега. Так владелец видит настоящие изменения версии, а не описание
# прошлого релиза: v0.19.0 и v0.20.0 ушли с текстом от v0.16.0.
#
#   bash scripts/release_notes_build.sh v0.21.0 [notes.md] [out.md]
#
# Код 1 — ручная часть не про этот тег (проверяет release_notes_check.py).
set -uo pipefail
cd "$(dirname "$0")/.." || exit 1

tag="${1:?нужен тег: bash scripts/release_notes_build.sh v0.21.0}"
notes="${2:-dist/RELEASE_NOTES.md}"
out="${3:-/tmp/notes-$tag.md}"

# Диагностика — в stderr: stdout у скрипта ровно одна строка, путь к готовому файлу
# (его забирает `NOTES_FINAL=$(...)` в release_now.sh).
python3 scripts/release_notes_check.py --tag "$tag" --notes "$notes" >&2 || exit 1

{
  cat "$notes"
  echo
  # Список коммитов нужен по уже существующему тегу: в release_now.sh он создан
  # шагом раньше, в publish_release.sh — до вызова сборки текста.
  python3 scripts/changelog.py --tag "$tag" 2>/dev/null || true
} > "$out"

echo "$out"
