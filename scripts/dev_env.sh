#!/usr/bin/env sh
# Окружение разработки: сборка идёт мимо маленького диска /workspace (25 ГБ).
# Артефакты живут на большом диске контейнера; рабочая копия остаётся лёгкой.
# Использование: . scripts/dev_env.sh
_repo_root="$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")/.." 2>/dev/null && pwd)"
# Постоянный том: тулчейн и кэш реестра переживают перезапуск контейнера.
if [ -x "$_repo_root/.toolchain/cargo/bin/cargo" ]; then
  export RUSTUP_HOME="$_repo_root/.toolchain/rustup"
  export CARGO_HOME="$_repo_root/.toolchain/cargo"
else
  export RUSTUP_HOME="${RUSTUP_HOME:-$HOME/rustenv/rustup}"
  export CARGO_HOME="${CARGO_HOME:-$HOME/rustenv/cargo}"
fi
# Каталог сборки — вне рабочей копии: 25 ГБ /workspace под исходники.
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/build/neurogruzchik}"
export PATH="$CARGO_HOME/bin:$PATH"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/build/neurogruzchik}"
export CARGO_INCREMENTAL="${CARGO_INCREMENTAL:-0}"
mkdir -p "$CARGO_TARGET_DIR"

# Перед работой проверяем место: при нехватке чистим восстановимое.
_dev_dir="$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")" 2>/dev/null && pwd)"

# На хосте может не быть pkg-config: ставим локальный shim (без root).
if ! command -v pkg-config >/dev/null 2>&1 && [ -x "$_dev_dir/dev_host_deps.sh" ]; then
  . "$_dev_dir/dev_host_deps.sh" >/dev/null
fi
if [ -n "$_dev_dir" ] && [ -x "$_dev_dir/disk_guard.sh" ]; then
  "$_dev_dir/disk_guard.sh" || true
fi
