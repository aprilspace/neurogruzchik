#!/bin/sh
# Git credential helper для записи в GitHub: отдаёт PAT из секрета
# OpenHandsCloudFreeDeepSeek. Секрет не хранится в файле и не печатается.
# Если переменной нет — helper молчит, и git переходит к следующему helper
# (OpenHands, только чтение), то есть ничего не ломается.
[ "$1" = "get" ] || exit 0
cat >/dev/null
[ -n "${OpenHandsCloudFreeDeepSeek:-}" ] || exit 0
printf 'username=aprilspace\npassword=%s\n' "$OpenHandsCloudFreeDeepSeek"
