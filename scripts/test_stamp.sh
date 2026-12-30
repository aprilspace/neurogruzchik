#!/usr/bin/env bash
# Отметка об успешном прогоне тестов. Нужна хуку: при снятом локе (checks=on)
# коммит кода без свежей отметки не проходит.
#   bash scripts/test_stamp.sh
set -euo pipefail
cd "$(dirname "$0")/.." || exit 1
. scripts/dev_env.sh >/dev/null 2>&1 || true
(cd core && cargo test --lib --release)
(cd app && cargo test --lib --release)
date +%s > "$(git rev-parse --git-dir)/tests_ok_stamp"
echo "отметка тестов поставлена: $(date -d "@$(cat "$(git rev-parse --git-dir)/tests_ok_stamp")" '+%H:%M:%S')"
