#!/usr/bin/env bash
# Ждёт независимый QA-отчёт с вердиктом READY для указанного SHA и только тогда
# публикует релиз: guard -> коммит отчёта -> push -> локальная сборка APK -> тег ->
# gh release create. С 30.12.2026 APK собирается только локально (docs/CONTEXT.md §0.26),
# CI APK не собирает и релизы не публикует.
# Нужен, когда квота облачного QA исчерпана: релиз не блокируется вручную,
# но и не выходит раньше вердикта READY (AGENTS.md, «Железные правила процесса»).
#
#   bash scripts/release_after_qa.sh --tag v0.7.2 --sha <40hex> \
#       --report docs/qa/v0.7.2-qa-1.md --prompt .agent_tmp/qa_prompt_a1.md \
#       [--retry-min 10] [--max-hours 6]
set -uo pipefail
cd "$(dirname "$0")/.." || exit 1

TAG=""; SHA=""; REPORT=""; PROMPT=""; RETRY_MIN=10; MAX_HOURS=6; NO_QA=0
need_value() {
  [ $# -ge 2 ] && [ -n "${2:-}" ] || { echo "нужно значение для ${1:-аргумента}" >&2; exit 2; }
}

while [ $# -gt 0 ]; do
  case "$1" in
    --tag) need_value "$@"; TAG="${2:-}"; shift 2 ;;
    --sha) need_value "$@"; SHA="${2:-}"; shift 2 ;;
    --report) need_value "$@"; REPORT="${2:-}"; shift 2 ;;
    --prompt) need_value "$@"; PROMPT="${2:-}"; shift 2 ;;
    --retry-min) need_value "$@"; RETRY_MIN="${2:-10}"; shift 2 ;;
    --max-hours) need_value "$@"; MAX_HOURS="${2:-6}"; shift 2 ;;
    --no-qa) NO_QA=1; shift ;;
    *) echo "неизвестный аргумент: $1" >&2; exit 2 ;;
  esac
done
[ -n "$TAG" ] && [ -n "$SHA" ] && [ -n "$REPORT" ] || { echo "нужны --tag --sha --report" >&2; exit 2; }

log() { echo "[$(date +%H:%M:%S)] $*"; }

# Тег и релиз требуют права Contents: write. У штатного $GITHUB_TOKEN его нет: 30.12.2026
# он дал HTTP 403 «Resource not accessible by integration» (D-1). Подставлять его в
# качестве запасного нельзя: запрос уходит и падает вместо явного отказа (QA M-4).
if [ -z "${OpenHandsCloudFreeDeepSeek:-}" ]; then
  log "нет PAT \$OpenHandsCloudFreeDeepSeek — публикация невозможна: тег и релиз требуют права Contents: write, штатный \$GITHUB_TOKEN получает HTTP 403 (M-4)"
  exit 9
fi

# Лок этапа: пока идёт этап одним проходом без проверок, публикация запрещена.
# Проверка стоит после PAT, чтобы отказ без PAT остался с кодом 9 (M-4).
if ! python3 scripts/stage_lock.py --check release; then
  log "релиз запрещён локом этапа (docs/STAGE.lock) — лок снимает владелец или технадзор"
  exit 10
fi

verdict() {
  [ -s "$REPORT" ] || return 1
  head -2 "$REPORT" | grep -q "reviewed_sha: $SHA" || return 1
  # NOT READY отвергается до проверки READY: «verdict: NOT READY» не должно совпасть
  # с шаблоном READY ни при каком порядке проверок.
  if head -2 "$REPORT" | grep -qi "NOT READY"; then return 1; fi
  head -2 "$REPORT" | grep -qE "verdict:[[:space:]]*READY[[:space:]]*$" || return 1
  return 0
}

deadline=$(( $(date +%s) + MAX_HOURS * 3600 ))
while :; do
  if verdict; then
    log "QA READY для $SHA — публикую $TAG"
    break
  fi
  [ "$(date +%s)" -ge "$deadline" ] && { log "истекло время ожидания QA"; exit 3; }
  log "QA ещё не READY, пробую облачную сессию (${RETRY_MIN} мин до следующей попытки)"
  if [ "$NO_QA" -eq 1 ]; then
    sleep $(( RETRY_MIN * 60 ))
    continue
  fi
  if [ -n "$PROMPT" ]; then
    python3 scripts/qa_cloud.py --sha "$SHA" --title "QA $TAG" \
      --prompt-file "$PROMPT" --out "$REPORT" --timeout 3000 >> /tmp/release_qa.log 2>&1 &
    qa_pid=$!
    wait "$qa_pid"
  fi
  verdict && continue
  sleep $(( RETRY_MIN * 60 ))
done

# Отчёт коммитим ДО сторожа: сторож ищет отчёты в дереве коммита, а свежий отчёт
# лежит только в рабочем дереве. Порядок «commit -> push -> guard -> tag» проверен
# на v0.7.2 (обратный порядок давал отказ «нет QA-отчёта с вердиктом READY»).
git add "$REPORT" docs/PLAN.md 2>/dev/null
git commit -q -m "docs(qa): отчёт независимого QA $TAG (READY, $SHA)

Co-authored-by: openhands <openhands@all-hands.dev>" 2>/dev/null
bash scripts/push_main.sh || { log "push не прошёл"; exit 5; }

# Сторож получает HEAD, а не проверенный SHA: `--sha` в release_guard.py становится
# вторым концом сравнения product_code_unchanged, и с проверенным SHA он сравнивал бы
# коммит сам с собой (QA M-5). Что QA смотрел именно $SHA, проверяет verdict() выше.
HEAD_SHA="$(git rev-parse HEAD)"
git merge-base --is-ancestor "$SHA" "$HEAD_SHA" \
  || { log "проверенный $SHA не предок HEAD — релиз невозможен"; exit 8; }
python3 scripts/release_guard.py --tag "$TAG" --sha "$HEAD_SHA" --report "$REPORT" \
  || { log "guard не пропустил релиз"; exit 4; }

# Сборка APK — локальная (решение владельца 30.12.2026, docs/CONTEXT.md §0.26).
# Ключ подписи должен быть в окружении: без него local_apk.sh отказывает.
if [ -z "${ANDROID_KEYSTORE_PASSWORD:-}" ] ||
   { [ -z "${ANDROID_KEYSTORE_BASE64:-}" ] && [ -z "${ANDROID_KEYSTORE_PATH:-}" ]; }; then
  log "нет постоянного ключа CN=NeuroGruzchik Release в окружении — APK не собирается"
  exit 11
fi
bash scripts/local_apk.sh || { log "локальная сборка APK не прошла"; exit 11; }
. "$(dirname "$0")/persist_env.sh"
APK="${APK:-$PERSIST_ROOT/dist/neurogruzchik-arm64-v8a.apk}"
SUMS="$PERSIST_ROOT/dist/SHA256SUMS.txt"
[ -s "$APK" ] && [ -s "$SUMS" ] || { log "нет $APK или $SUMS после сборки"; exit 11; }
( cd "$(dirname "$APK")" && sha256sum -c SHA256SUMS.txt )   || { log "SHA256 собранного APK не сходится с SHA256SUMS.txt"; exit 11; }
log "APK собран: $APK"

# Тег ставим на HEAD main — коммит с отчётом QA: guard ищет отчёт в дереве тега,
# поэтому тег на проверенном SHA без отчёта получал отказ.
if git rev-parse -q --verify "refs/tags/$TAG" >/dev/null; then
  log "тег $TAG уже существует — не двигаю (правило AGENTS.md), релиз не публикую"
  exit 7
fi
git tag "$TAG" || { log "не удалось поставить тег $TAG"; exit 5; }
git -c credential.helper= \
    -c credential.helper='!f() { echo "username=aprilspace"; echo "password=$OpenHandsCloudFreeDeepSeek"; }; f' \
    push origin "$TAG" || { log "не удалось запушить тег $TAG"; exit 5; }

REL_TOKEN="${OpenHandsCloudFreeDeepSeek}"
NOTES="$(python3 scripts/changelog.py --tag "$TAG" 2>/dev/null || echo "Релиз $TAG")"
if ! GH_TOKEN="$REL_TOKEN" gh release create "$TAG" "$APK" "$SUMS" \
     --repo aprilspace/neurogruzchik --title "Нейрогрузчик $TAG — ARM64 APK" \
     --notes "$NOTES"; then
  log "gh release create не прошёл: нужен PAT с правом Contents: write в \$OpenHandsCloudFreeDeepSeek"
  exit 6
fi
log "релиз $TAG опубликован из локального APK"
GH_TOKEN="$REL_TOKEN" gh release view "$TAG" --repo aprilspace/neurogruzchik \
  --json assets --jq '.assets[] | "\(.name) \(.size)"' | tee -a /tmp/release_assets.txt
