#!/usr/bin/env bash
# Публикация релиза одним шагом (AGENTS.md §0.2, «Публикация релиза — один скрипт»):
# push main -> сверка удалённого SHA -> тег и push тега -> релиз через REST API ->
# загрузка APK -> проверка, что релиз не черновик и asset в состоянии uploaded.
#
# Запускать ТОЛЬКО с упоминанием имени секрета: песочница подставляет секрет в окружение
# по упоминанию имени, иначе переменная пуста по построению (инцидент 31.12.2026).
#
#   echo "PAT: ${OpenHandsCloudFreeDeepSeek:+есть}" && bash scripts/publish_release.sh v0.10.2
#
# Переменные: APK (путь к APK), RELEASE_NOTES (путь к ченжлогу), RELEASE_TITLE.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 1

TAG="${1:-}"
REPO="aprilspace/neurogruzchik"
NOTES="${RELEASE_NOTES:-dist/RELEASE_NOTES.md}"
. "$(dirname "$0")/persist_env.sh"
APK="${APK:-$PERSIST_ROOT/dist/neurogruzchik-arm64-v8a.apk}"
TITLE="${RELEASE_TITLE:-$TAG}"

log() { echo "[$(date +%H:%M:%S)] $*"; }
die() { echo "ОТКАЗ: $*" >&2; exit 1; }

[ -n "$TAG" ] || die "нужен тег: bash scripts/publish_release.sh v0.10.2"

if [ -z "${OpenHandsCloudFreeDeepSeek:-}" ]; then
  cat >&2 <<'MSG'
ОТКАЗ: $OpenHandsCloudFreeDeepSeek пуста.
Скорее всего имя секрета не упомянуто в тексте команды — тогда песочница его не
подставляет, и это НЕ доказывает, что секрета нет (инцидент 31.12.2026).
Правильная форма:
  echo "PAT: ${OpenHandsCloudFreeDeepSeek:+есть}" && bash scripts/publish_release.sh <tag>
MSG
  exit 9
fi

PAT="$OpenHandsCloudFreeDeepSeek"
API="https://api.github.com/repos/$REPO"

if [ -n "$(git status --porcelain)" ]; then
  die "рабочая копия не чистая: сначала закоммитить (git status --short)"
fi

[ -f "$NOTES" ] || die "нет ченжлога $NOTES (релиз без ченжлога — дефект, AGENTS.md §0.2)"
NOTES=$(bash scripts/release_notes_build.sh "$TAG" "$NOTES") || die "ченжлог не прошёл проверку"
[ -f "$APK" ] || die "нет APK $APK"

local_sha=$(git rev-parse HEAD)

log "push main ($local_sha)"
if ! git -c credential.helper= \
        -c credential.helper='!f() { echo "username=aprilspace"; echo "password=$OpenHandsCloudFreeDeepSeek"; }; f' \
        push -q origin main; then
  die "push main не прошёл — диагностика: echo \"PAT: \${OpenHandsCloudFreeDeepSeek:+есть}\" && bash scripts/check_access.sh"
fi
remote_sha=$(git ls-remote origin main | awk '{print $1}')
[ "$remote_sha" = "$local_sha" ] || die "расхождение: локально $local_sha, на GitHub $remote_sha"
log "main = $remote_sha"

if ! git rev-parse -q --verify "refs/tags/$TAG" >/dev/null; then
  git tag "$TAG" "$local_sha" || die "не удалось создать тег $TAG"
fi
log "push тега $TAG"
git -c credential.helper= \
    -c credential.helper='!f() { echo "username=aprilspace"; echo "password=$OpenHandsCloudFreeDeepSeek"; }; f' \
    push -q -f origin "refs/tags/$TAG:refs/tags/$TAG" || die "push тега не прошёл"

rel_json=$(jq -n --arg tag "$TAG" --arg name "$TITLE" --rawfile body "$NOTES" \
  '{tag_name:$tag, name:$name, body:$body, draft:false, prerelease:false}')

rel=$(curl -fsS -X POST -H "Authorization: Bearer $PAT" -H "Accept: application/vnd.github+json" \
      -d "$rel_json" "$API/releases" 2>/dev/null)
rid=$(printf '%s' "$rel" | jq -r '.id // empty')
if [ -z "$rid" ]; then
  rid=$(curl -fsS -H "Authorization: Bearer $PAT" "$API/releases/tags/$TAG" | jq -r '.id // empty')
  [ -n "$rid" ] || die "релиз $TAG не создан и не найден"
  log "релиз $TAG уже существует (id $rid) — обновляю ченжлог"
  curl -fsS -X PATCH -H "Authorization: Bearer $PAT" -H "Accept: application/vnd.github+json" \
       -d "$rel_json" "$API/releases/$rid" >/dev/null || die "не удалось обновить релиз"
fi
log "релиз id $rid"

asset_name=$(basename "$APK")
have=$(curl -fsS -H "Authorization: Bearer $PAT" "$API/releases/$rid/assets" \
       | jq -r --arg n "$asset_name" '.[] | select(.name==$n) | .state' | head -1)
if [ "$have" = "uploaded" ]; then
  log "asset $asset_name уже загружен"
else
  log "загрузка $asset_name ($(stat -c%s "$APK") байт)"
  curl -fsS -X POST -H "Authorization: Bearer $PAT" \
       -H "Content-Type: application/vnd.android.package-archive" \
       --data-binary "@$APK" \
       "https://uploads.github.com/repos/$REPO/releases/$rid/assets?name=$asset_name" \
       >/dev/null || die "загрузка APK не прошла"
fi

check=$(curl -fsS -H "Authorization: Bearer $PAT" "$API/releases/$rid")
draft=$(printf '%s' "$check" | jq -r '.draft')
state=$(printf '%s' "$check" | jq -r --arg n "$asset_name" '.assets[] | select(.name==$n) | .state')
url=$(printf '%s' "$check" | jq -r '.html_url')
[ "$draft" = "false" ] || die "релиз остался черновиком"
[ "$state" = "uploaded" ] || die "asset $asset_name в состоянии '$state', ожидалось uploaded"

log "OK: $url"
log "APK: $asset_name, sha256 $(sha256sum "$APK" | awk '{print $1}')"
