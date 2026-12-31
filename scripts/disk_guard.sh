#!/usr/bin/env bash
# Защита от переполнения диска: разработка не должна останавливаться из-за места.
#
# Правило: рабочая копия (маленький том /workspace, 25 ГБ) хранит только исходники.
# Сборка идёт в CARGO_TARGET_DIR на большом томе; кэш реестра — в CARGO_HOME.
#
# Использование:
#   scripts/disk_guard.sh            # проверить и при нехватке почистить
#   scripts/disk_guard.sh --check    # только проверка (код 1, если места мало)
#   MIN_FREE_GB=10 scripts/disk_guard.sh
set -u

MIN_FREE_GB="${MIN_FREE_GB:-5}"
CHECK_ONLY=0
[ "${1:-}" = "--check" ] && CHECK_ONLY=1

REPO="$(cd "$(dirname "$0")/.." && pwd)"
. "$(cd "$(dirname "$0")" && pwd)/persist_env.sh"
TARGET_DIR="${CARGO_TARGET_DIR:-$PERSIST_ROOT/target}"

avail_gb() { # $1 — путь
  df -Pk "$1" 2>/dev/null | awk 'NR==2 {printf "%d", $4/1024/1024}'
}

report() {
  printf 'диск: %s — %s ГБ свободно (нужно ≥ %s ГБ)\n' "$1" "$2" "$MIN_FREE_GB"
}

need=0
for d in "$TARGET_DIR" "$REPO" /tmp; do
  [ -d "$d" ] || continue
  free=$(avail_gb "$d")
  report "$d" "$free"
  [ "$free" -lt "$MIN_FREE_GB" ] && need=1
done

# Артефакты внутри рабочей копии — главная причина переполнения: их там быть не должно.
stray=$(find "$REPO" -maxdepth 3 -type d -name target -not -path "*/proto/*" 2>/dev/null)
if [ -n "$stray" ]; then
  echo "ВНИМАНИЕ: target/ внутри рабочей копии (переполнит маленький том):"
  echo "$stray" | sed 's/^/  /'
  echo "  сборка должна идти через: . scripts/dev_env.sh"
  [ "$CHECK_ONLY" -eq 0 ] && rm -rf $stray && echo "  удалено"
fi

if [ "$need" -eq 0 ]; then
  echo "ОК: места достаточно"
  exit 0
fi

[ "$CHECK_ONLY" -eq 1 ] && { echo "МАЛО МЕСТА"; exit 1; }

echo "Мало места — чищу восстановимое (кэш реестра, старые логи, инкрементальные каталоги)"

# 1. Старые логи и временные файлы.
find /tmp -maxdepth 1 -type f \( -name "*.log" -o -name "*.zip" -o -name "*.out" \) -mtime +0 -delete 2>/dev/null

# 2. Инкрементальные каталоги: при CARGO_INCREMENTAL=0 они не нужны.
rm -rf "$TARGET_DIR"/*/incremental 2>/dev/null
rm -rf "$TARGET_DIR"/debug/incremental 2>/dev/null

# 3. Кэш скачанных .crate — восстановится при следующей сборке.
rm -rf "${CARGO_HOME:-$PERSIST_ROOT/cargo}"/registry/cache/*/*.crate 2>/dev/null

# 4. Кэши системы сборки.
rm -rf "$HOME/.cache"/cc 2>/dev/null

for d in "$TARGET_DIR" "$REPO" /tmp; do
  [ -d "$d" ] || continue
  report "$d" "$(avail_gb "$d")"
done

if [ "$(avail_gb "$TARGET_DIR")" -lt "$MIN_FREE_GB" ]; then
  echo "ВСЁ ЕЩЁ МАЛО МЕСТА: удалите старые сборки: rm -rf $TARGET_DIR" >&2
  exit 1
fi
echo "ОК: место освобождено"
