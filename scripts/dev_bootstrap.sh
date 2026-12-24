#!/usr/bin/env bash
# Восстановление среды разработки одной командой (после перезапуска контейнера).
# Тулчейн и кэш реестра — на постоянном томе репозитория, каталог сборки — вне
# рабочей копии, чтобы 25 ГБ /workspace не забивались.
set -eu

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export RUSTUP_HOME="$REPO/.toolchain/rustup"
export CARGO_HOME="$REPO/.toolchain/cargo"

if [ ! -x "$CARGO_HOME/bin/cargo" ]; then
  echo "ставлю Rust в $REPO/.toolchain"
  curl -sSf https://sh.rustup.rs -o /tmp/rustup-init.sh
  sh /tmp/rustup-init.sh -y --profile minimal --default-toolchain stable --no-modify-path
fi

"$CARGO_HOME/bin/cargo" --version
echo "готово. Дальше: . scripts/dev_env.sh"
