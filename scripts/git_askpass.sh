#!/bin/sh
# Git спрашивает логин/пароль только тогда, когда ни один helper не ответил.
# В этом репозитории это всегда одна причина: пустая $OpenHandsCloudFreeDeepSeek
# (секрет подставляется, лишь когда его имя есть в тексте команды).
# Без этого скрипта git вешает интерактивный запрос пароля, и агент читает это
# как «доступ потерян», идёт за read-only $GITHUB_TOKEN и получает 403.
echo "git_askpass: пароля нет — запись идёт только PAT-ом." >&2
echo "git_askpass: выполните: echo \"PAT: \${OpenHandsCloudFreeDeepSeek:+есть}\" && bash scripts/push_main.sh" >&2
echo "git_askpass: диагностика: bash scripts/check_access.sh" >&2
exit 1
