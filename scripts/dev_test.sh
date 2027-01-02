#!/usr/bin/env bash
# Тесты ядра и приложения одной командой, с логом и проверкой места.
set -eu
REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
. "$REPO/scripts/dev_env.sh" >/dev/null
. "$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")" && pwd)/persist_env.sh"
LOG_DIR="$PERSIST_ROOT/logs"; mkdir -p "$LOG_DIR"

run() { # $1 — каталог, $2 — имя лога
  echo "== $1"
  ( cd "$REPO/$1" && cargo test ) > "$LOG_DIR/$2.log" 2>&1 || {
    echo "ОШИБКА, лог: $LOG_DIR/$2.log"; grep -E "^error" -A6 "$LOG_DIR/$2.log" | head -40; exit 1; }
  grep -E "test result" "$LOG_DIR/$2.log" | sed 's/^/  /'
}

run core core-tests
run app app-tests
run glass glass-tests
echo "все тесты прошли"
