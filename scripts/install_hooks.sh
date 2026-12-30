#!/usr/bin/env bash
# Включает версионированные хуки из .githooks (в .git/config, локально).
# Запускать после клонирования: bash scripts/install_hooks.sh
set -euo pipefail
cd "$(dirname "$0")/.." || exit 1
git config core.hooksPath .githooks
chmod +x .githooks/* 2>/dev/null || true
echo "core.hooksPath = $(git config --get core.hooksPath)"
ls -1 .githooks
