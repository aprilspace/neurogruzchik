#!/usr/bin/env bash
# Проверка доступа к GitHub до начала работы (AGENTS.md §0.2).
# Проверяет ВСЕ предусмотренные способы и печатает вердикт. Секреты не выводит.
# Код 0 — запись в main подтверждена, 1 — нет (тогда работу с GitHub не начинать),
# 9 — вердикт недостоверен: секрет не подставлен, имя не упомянуто в команде.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 1

fail=0
ok()   { printf '  %-42s %s\n' "$1" "ok"; }
bad()  { printf '  %-42s %s\n' "$1" "ОТКАЗ"; fail=1; }

echo "== Окружение"
printf '  %-42s %s\n' "git root" "$(git rev-parse --show-toplevel 2>/dev/null || echo '—')"
printf '  %-42s %s\n' "ветка" "$(git rev-parse --abbrev-ref HEAD 2>/dev/null || echo '—')"
printf '  %-42s %s\n' "remote origin" "$(git remote get-url origin 2>/dev/null || echo '—')"
printf '  %-42s %s\n' "локальный HEAD" "$(git rev-parse --short HEAD 2>/dev/null || echo '—')"

echo "== GitHub"
if git ls-remote --exit-code origin main >/dev/null 2>&1; then ok "чтение (ls-remote)"; else bad "чтение (ls-remote)"; fi
if [ -n "${OpenHandsCloudFreeDeepSeek:-}" ]; then
  ok "секрет OpenHandsCloudFreeDeepSeek"
else
  bad "секрет OpenHandsCloudFreeDeepSeek"
  cat <<'MSG'
      ВАЖНО: пустая переменная почти всегда значит, что имя секрета не упомянуто
      в тексте команды — песочница подставляет секрет только по упоминанию имени.
      Это НЕ доказательство отсутствия доступа (инцидент 31.12.2026).
      Правильная форма:  echo "PAT: ${OpenHandsCloudFreeDeepSeek:+есть}"; bash scripts/check_access.sh
MSG
fi
if [ -n "${GITHUB_TOKEN:-}" ]; then
  printf '  %-42s %s\n' "GITHUB_TOKEN" "есть (по документации только чтение)"
else
  printf '  %-42s %s\n' "GITHUB_TOKEN" "нет"
fi

echo "== Право записи в main (push --dry-run, без побочных эффектов)"
if [ -n "${OpenHandsCloudFreeDeepSeek:-}" ] && \
   git -c credential.helper= \
       -c credential.helper='!f() { echo "username=aprilspace"; echo "password=$OpenHandsCloudFreeDeepSeek"; }; f' \
       push --dry-run origin HEAD:main >/dev/null 2>&1; then
  ok "через PAT (OpenHandsCloudFreeDeepSeek)"
else
  bad "через PAT (OpenHandsCloudFreeDeepSeek)"
fi
if git -c credential.helper= \
     -c credential.helper="$PWD/scripts/git_credential_pat.sh" \
     push --dry-run origin HEAD:main >/dev/null 2>&1; then
  ok "через scripts/git_credential_pat.sh"
else
  bad "через scripts/git_credential_pat.sh"
fi
if git push --dry-run origin HEAD:main >/dev/null 2>&1; then
  ok "обычный git push (настроенная цепочка)"
else
  bad "обычный git push (настроенная цепочка)"
fi
if git -c credential.helper= -c credential.helper="$HOME/.openhands/git-credential-helper github" \
     push --dry-run origin HEAD:main >/dev/null 2>&1; then
  printf '  %-42s %s\n' "helper OpenHands (ожидаем отказ)" "неожиданно ok"
else
  printf '  %-42s %s\n' "helper OpenHands (ожидаем отказ)" "отказ (норма)"
fi

echo
if [ "$fail" -eq 0 ]; then
  echo "ИТОГ: запись в main подтверждена — можно работать и публиковать."
  exit 0
fi
# Пустая переменная — не доказательство отсутствия доступа: секрет подставляется
# только по упоминанию имени в тексте команды (AGENTS.md §0.2, инцидент 31.12.2026).
if [ -z "${OpenHandsCloudFreeDeepSeek:-}" ]; then
  echo "ИТОГ: вердикт НЕДОСТОВЕРЕН — секрет не подставлен, поэтому проверка записи"
  echo "ничего не доказывает. Это не отказ доступа."
  echo
  echo "Повторить запуск с упоминанием имени секрета:"
  echo '  echo "PAT: ${OpenHandsCloudFreeDeepSeek:+есть}"; bash scripts/check_access.sh'
  exit 9
fi
echo "ИТОГ: записи в main НЕТ. Не начинать публикацию: проверить секрет"
echo "OpenHandsCloudFreeDeepSeek и настройку helper (AGENTS.md §0.2, docs/CONTEXT.md §3)."
exit 1
