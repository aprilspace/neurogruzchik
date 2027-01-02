#!/usr/bin/env bash
# Защита от переполнения диска: разработка не должна останавливаться из-за места.
#
# Правило: рабочая копия (маленький том /workspace, 25 ГБ) хранит только исходники.
# Сборка идёт в CARGO_TARGET_DIR на большом томе; кэш реестра — в CARGO_HOME.
#
# Тот же том /workspace держит состояние агент-сервера (/var/openhands). Когда он
# заполняется, сервер не может записать событие: чат отвечает
# `500 ... No space left on device` и молчит. Инцидент 02.01.2027 — 13 553 сырых
# bash-лога добили том до нуля. Поэтому такие логи режутся здесь, а не «когда-нибудь».
#
# Использование:
#   scripts/disk_guard.sh            # проверить и при нехватке почистить
#   scripts/disk_guard.sh --check    # только проверка (код 1, если места мало)
#   MIN_FREE_GB=10 scripts/disk_guard.sh
#   OH_BASH_EVENTS_DIR=/путь         # где искать сырые логи агента (для тестов)
#   OH_TMP_SCAN_DIR=/путь            # что считать «временным» томом (для тестов)
#   OH_REPO_DIR=/путь                # что считать рабочей копией (для тестов)
set -u

# Порог 8 ГБ: том общий с состоянием агент-сервера, запас нужен на его запись.
MIN_FREE_GB="${MIN_FREE_GB:-8}"
CHECK_ONLY=0
[ "${1:-}" = "--check" ] && CHECK_ONLY=1

# OH_REPO_DIR — подмена рабочей копии для проверок на временных каталогах.
REPO="${OH_REPO_DIR:-$(cd "$(dirname "$0")/.." && pwd)}"
. "$(cd "$(dirname "$0")" && pwd)/persist_env.sh"
TARGET_DIR="${CARGO_TARGET_DIR:-$PERSIST_ROOT/target}"
BASH_EVENTS="${OH_BASH_EVENTS_DIR:-/var/openhands/bash_events}"
TMP_SCAN="${OH_TMP_SCAN_DIR:-/tmp}"

avail_gb() { # $1 — путь
  df -Pk "$1" 2>/dev/null | awk 'NR==2 {printf "%d", $4/1024/1024}'
}

report() {
  printf 'диск: %s — %s ГБ свободно (нужно ≥ %s ГБ)\n' "$1" "$2" "$MIN_FREE_GB"
}

# Сырые логи bash-сессий агента растут без предела и лежат на томе рабочей копии.
# Это не история диалога (она в /var/openhands/conversations), поэтому старое
# удаляется всегда, даже когда места ещё хватает.
prune_bash_events() { # $1 — сколько суток хранить
  [ -d "$BASH_EVENTS" ] || return 0
  local before after
  before=$(find "$BASH_EVENTS" -type f 2>/dev/null | wc -l)
  find "$BASH_EVENTS" -type f -mtime +"$1" -delete 2>/dev/null
  after=$(find "$BASH_EVENTS" -type f 2>/dev/null | wc -l)
  if [ "$before" -ne "$after" ]; then
    printf '  bash-логи агента: удалено %s файлов старше %s дн.\n' "$((before - after))" "$1"
  fi
  return 0
}

prune_bash_events 7

need=0
for d in "$TARGET_DIR" "$REPO" "$TMP_SCAN"; do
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
find "$TMP_SCAN" -maxdepth 1 -type f \( -name "*.log" -o -name "*.zip" -o -name "*.out" \) -mtime +0 -delete 2>/dev/null

# 2. Сырые bash-логи агента: сутки вместо недели.
prune_bash_events 1

# 3. Инкрементальные каталоги: при CARGO_INCREMENTAL=0 они не нужны.
rm -rf "$TARGET_DIR"/*/incremental 2>/dev/null
rm -rf "$TARGET_DIR"/debug/incremental 2>/dev/null

# 4. Кэш скачанных .crate — восстановится при следующей сборке.
rm -rf "${CARGO_HOME:-$PERSIST_ROOT/cargo}"/registry/cache/*/*.crate 2>/dev/null

# 5. Кэши системы сборки.
rm -rf "$HOME/.cache"/cc 2>/dev/null

for d in "$TARGET_DIR" "$REPO" "$TMP_SCAN"; do
  [ -d "$d" ] || continue
  report "$d" "$(avail_gb "$d")"
done

# Решает самый тесный том: рабочая копия и каталог сборки могут быть на разных дисках.
worst=""
for d in "$TARGET_DIR" "$REPO" "$TMP_SCAN"; do
  [ -d "$d" ] || continue
  f=$(avail_gb "$d")
  [ -n "$f" ] || continue
  if [ -z "$worst" ] || [ "$f" -lt "$worst" ]; then worst=$f; fi
done

if [ -n "$worst" ] && [ "$worst" -lt "$MIN_FREE_GB" ]; then
  echo "ВСЁ ЕЩЁ МАЛО МЕСТА: удалите старые сборки: rm -rf $TARGET_DIR" >&2
  exit 1
fi
echo "ОК: место освобождено"
