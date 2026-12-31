#!/usr/bin/env sh
# Где хранить восстановимое: SDK, кэш сборки, APK.
#
# Контейнер при перезапуске теряет overlay (весь /, включая $HOME), а /workspace —
# постоянный том. Поэтому тяжёлое окружение живёт на /workspace/.build, а не в
# $HOME/build: иначе после каждого перезапуска приходится заново ставить Rust и
# Android SDK. Подключать через `. scripts/persist_env.sh`.
#
# Переопределение: PERSIST_ROOT=/путь (например, если /workspace станет маленьким).

_persist_pick() {
  if [ -n "${PERSIST_ROOT:-}" ]; then
    printf '%s' "$PERSIST_ROOT"
    return
  fi
  # /workspace — постоянный том; проверяем, что он есть и в него можно писать.
  if [ -d /workspace ] && [ -w /workspace ]; then
    printf '%s' "/workspace/.build"
    return
  fi
  printf '%s' "$HOME/build"
}

PERSIST_ROOT="$(_persist_pick)"
export PERSIST_ROOT
mkdir -p "$PERSIST_ROOT" 2>/dev/null || true
