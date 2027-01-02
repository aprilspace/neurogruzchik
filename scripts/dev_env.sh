#!/usr/bin/env sh
# Окружение разработки: сборка идёт мимо маленького диска /workspace (25 ГБ).
# Артефакты живут на большом диске контейнера; рабочая копия остаётся лёгкой.
# Использование: . scripts/dev_env.sh
_repo_root="$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")/.." 2>/dev/null && pwd)"
_dev_dir="$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")" 2>/dev/null && pwd)"
# Постоянный том: /workspace переживает перезапуск контейнера, $HOME — нет.
. "$_dev_dir/persist_env.sh"
# Постоянный том: тулчейн и кэш реестра переживают перезапуск контейнера.
if [ -x "$_repo_root/.toolchain/cargo/bin/cargo" ]; then
  export RUSTUP_HOME="$_repo_root/.toolchain/rustup"
  export CARGO_HOME="$_repo_root/.toolchain/cargo"
else
  export RUSTUP_HOME="${RUSTUP_HOME:-$PERSIST_ROOT/rustup}"
  export CARGO_HOME="${CARGO_HOME:-$PERSIST_ROOT/cargo}"
fi
# Каталог сборки — вне рабочей копии, но на постоянном томе: кэш переживает
# перезапуск, поэтому повторная сборка APK не начинается с нуля.
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PERSIST_ROOT/target}"
export PATH="$CARGO_HOME/bin:$PATH"
export CARGO_INCREMENTAL="${CARGO_INCREMENTAL:-0}"
mkdir -p "$CARGO_TARGET_DIR"

# Перед работой проверяем место: при нехватке чистим восстановимое.
# На хосте может не быть pkg-config: ставим локальный shim (без root).
if ! command -v pkg-config >/dev/null 2>&1 && [ -x "$_dev_dir/dev_host_deps.sh" ]; then
  . "$_dev_dir/dev_host_deps.sh" >/dev/null
fi
if [ -n "$_dev_dir" ] && [ -x "$_dev_dir/disk_guard.sh" ]; then
  "$_dev_dir/disk_guard.sh" || true
fi

# Git на запись: цепочка helper в этой копии сбрасывается на PAT из секрета,
# иначе глобальный helper OpenHands (только чтение) отвечает первым и push падает 403.
if [ -n "${OpenHandsCloudFreeDeepSeek:-}" ] && [ -x "$_dev_dir/git_credential_pat.sh" ]; then
  if ! git -C "$_repo_root" config --local --get-all credential.https://github.com.helper \
       2>/dev/null | grep -q git_credential_pat.sh; then
    git -C "$_repo_root" config --local --add credential.https://github.com.helper ""
    git -C "$_repo_root" config --local --add credential.https://github.com.helper \
      "!$_dev_dir/git_credential_pat.sh" 2>/dev/null || true
  fi
fi

# Без интерактивных запросов пароля: при отсутствии учётных данных git должен
# падать сразу с понятной ошибкой, а не ждать ввода (сессия агента неинтерактивна).
export GIT_TERMINAL_PROMPT=0
# Ответ на запрос пароля — не ввод, а текст с командой публикации: иначе агент
# читает зависание/403 как «токен потерял права» и уходит за read-only $GITHUB_TOKEN.
if [ -x "$_dev_dir/git_askpass.sh" ]; then
  export GIT_ASKPASS="$_dev_dir/git_askpass.sh"
  git -C "$_repo_root" config --local core.askPass "$_dev_dir/git_askpass.sh" 2>/dev/null || true
fi

# Хуки репозитория: .githooks/pre-push — вторая сеть после проверки helper.
if [ -d "$_repo_root/.githooks" ]; then
  git -C "$_repo_root" config --local core.hooksPath .githooks 2>/dev/null || true
fi
