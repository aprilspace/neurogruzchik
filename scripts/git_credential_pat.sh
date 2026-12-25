#!/bin/sh
# Git credential helper для записи в GitHub: отдаёт PAT из секрета
# OpenHandsCloudFreeDeepSeek. Секрет не хранится в файле и не печатается.
# Если секрета нет — helper громко падает, а не отдаёт read-only токен:
# иначе git молча получает токен без прав и push заканчивается невнятным 403.
[ "$1" = "get" ] || exit 0
cat >/dev/null
if [ -z "${OpenHandsCloudFreeDeepSeek:-}" ]; then
  echo "git_credential_pat: нет секрета OpenHandsCloudFreeDeepSeek — запись в GitHub невозможна." >&2
  echo "git_credential_pat: диагностика всех способов — scripts/check_access.sh" >&2
  exit 1
fi
printf 'username=aprilspace\npassword=%s\n' "$OpenHandsCloudFreeDeepSeek"
