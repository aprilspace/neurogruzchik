#!/usr/bin/env bash
# Отстаёт ли выложенный APK от main. Релизный APK обязан быть собран с текущего HEAD:
# иначе владелец ставит APK без правок, которые уже в репозитории (инцидент 01.01.2027:
# v0.12.2 выложен, а 0.13.0 с правками списка кучи остался только в main).
#
# Коды выхода:
#   0 — APK соответствует HEAD (после последнего тега код приложения не менялся)
#   1 — APK отстаёт: код приложения или версия изменились после тега
#   2 — проверить нельзя (нет тегов, не git-репозиторий)
set -uo pipefail
cd "$(dirname "$0")/.." || exit 2

git rev-parse --git-dir >/dev/null 2>&1 || { echo "не git-репозиторий"; exit 2; }

last=$(git tag -l 'v*' --sort=-v:refname | head -1)
if [ -z "$last" ]; then
  echo "ОТСТАВАНИЕ: релизных тегов нет — APK не выложен ни разу."
  exit 2
fi

# Что попадает в APK: код приложения и ядра, разметка, версия.
changed=$(git diff --name-only "$last"..HEAD -- \
            app/src app/ui app/build.rs app/Cargo.toml core/src core/Cargo.toml 2>/dev/null)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' app/Cargo.toml | head -1)
tag_version=${last#v}

if [ -z "$changed" ] && [ "$version" = "$tag_version" ]; then
  echo "OK: APK $last соответствует HEAD ($(git rev-parse --short HEAD))."
  exit 0
fi

echo "ОТСТАВАНИЕ: выложен APK $last, а в main уже другое."
if [ "$version" != "$tag_version" ]; then
  echo "  версия в app/Cargo.toml: $version, тег: $tag_version"
fi
if [ -n "$changed" ]; then
  echo "  изменено после $last:"
  printf '%s\n' "$changed" | sed 's/^/    /'
fi
echo "  выложить одной командой: bash scripts/release_now.sh"
exit 1
