#!/usr/bin/env bash
# Выложить APK одной командой: тесты → коммит → push → сборка → тег → релиз → PROGRESS.
# Один шаг вместо шести ручных: шаг, прерванный на середине, не оставляет main с
# правками, которых нет в APK (инцидент 01.01.2027: v0.12.2 выложен, 0.13.0 остался
# только в main).
#
# Запуск: echo "PAT: ${OpenHandsCloudFreeDeepSeek:+есть}"; bash scripts/release_now.sh
# Версия берётся из app/Cargo.toml; поднимать её — отдельным коммитом до запуска.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 1

REPO=aprilspace/neurogruzchik
version=$(sed -n 's/^version = "\(.*\)"/\1/p' app/Cargo.toml | head -1)
tag="v$version"
[ -n "$version" ] || { echo "ОТКАЗ: не прочитал версию из app/Cargo.toml"; exit 1; }

if [ -z "${OpenHandsCloudFreeDeepSeek:-}" ]; then
  echo "ОТКАЗ: нет секрета OpenHandsCloudFreeDeepSeek — push и релиз невозможны."
  echo 'Запускать так: echo "PAT: ${OpenHandsCloudFreeDeepSeek:+есть}"; bash scripts/release_now.sh'
  exit 1
fi
export GH_TOKEN="$OpenHandsCloudFreeDeepSeek"

# Ключ подписи: постоянный том, пароль рядом. Без ключа APK не собираем (правило владельца).
: "${ANDROID_KEYSTORE_PATH:=/workspace/.apk-signing/release.keystore}"
if [ -z "${ANDROID_KEYSTORE_PASSWORD:-}" ] && [ -f /workspace/.apk-signing/pass.txt ]; then
  ANDROID_KEYSTORE_PASSWORD="$(cat /workspace/.apk-signing/pass.txt)"
fi
if [ -z "${ANDROID_KEYSTORE_PASSWORD:-}" ] || [ ! -f "$ANDROID_KEYSTORE_PATH" ]; then
  echo "ОТКАЗ: нет ключа CN=NeuroGruzchik Release ($ANDROID_KEYSTORE_PATH + пароль)."
  exit 1
fi
export ANDROID_KEYSTORE_PATH ANDROID_KEYSTORE_PASSWORD

echo "== 1/6 тесты"
bash scripts/dev_test.sh || exit 1
bash scripts/test_stamp.sh || exit 1

# Правило владельца: правка интерфейса выходит только со свежей склейкой
# «эталон / было / стало». Без этого регрессию видно уже после релиза.
if [ -n "$(git status --porcelain -- glass app/ui tools/preview)" ] &&
   [ -z "$(git status --porcelain -- docs/screens/preview/dock-compare.png)" ] &&
   [ -z "${NG_SKIP_COLLAGE:-}" ]; then
  echo "ОТКАЗ: правки интерфейса без свежей склейки дока."
  echo "Запусти python3 scripts/dock_match.py (он обновит docs/screens/preview/) и повтори."
  exit 1
fi

echo "== 2/6 коммит незакоммиченного"
if [ -n "$(git status --porcelain)" ]; then
  git add -A || exit 1
  git -c user.name=openhands -c user.email=openhands@all-hands.dev \
      commit -q -m "release $tag: правки перед выкладкой

Co-authored-by: openhands <openhands@all-hands.dev>" || exit 1
fi

echo "== 3/6 push"
# NG_RELEASE_STEP=1: страж дрейфа внутри push_main не останавливает выкладку, потому что
# APK собирается следующим шагом этой же команды (иначе релиз упирается в свой же коммит).
NG_RELEASE_STEP=1 bash scripts/push_main.sh || exit 1

echo "== 4/6 APK $tag"
bash scripts/local_apk.sh || exit 1
APK="${DIST_DIR:-/workspace/.build/dist}/neurogruzchik-arm64-v8a.apk"
SUMS="${DIST_DIR:-/workspace/.build/dist}/SHA256SUMS.txt"
[ -f "$APK" ] || { echo "ОТКАЗ: APK не найден ($APK)"; exit 1; }

echo "== 5/6 тег $tag"
if git rev-parse -q --verify "refs/tags/$tag" >/dev/null; then
  echo "тег $tag уже есть: переиспользую"
else
  git tag "$tag" || exit 1
  git -c credential.helper= \
      -c credential.helper='!f() { echo "username=aprilspace"; echo "password=$OpenHandsCloudFreeDeepSeek"; }; f' \
      push origin "$tag" || exit 1
fi

echo "== 6/6 релиз"
NOTES_FINAL=$(bash scripts/release_notes_build.sh "$tag") || exit 1
echo "текст релиза: $NOTES_FINAL"
if gh release view "$tag" --repo "$REPO" >/dev/null 2>&1; then
  gh release upload "$tag" "$APK" "$SUMS" --repo "$REPO" --clobber || exit 1
else
  gh release create "$tag" "$APK" "$SUMS" --repo "$REPO" \
     --title "Нейрогрузчик $tag — ARM64 APK" \
     --notes-file "$NOTES_FINAL" || exit 1
fi

bash scripts/progress.sh "выложен APK $tag ($(sha256sum "$APK" | cut -c1-12)…)" || true
bash scripts/apk_drift.sh
echo "ГОТОВО: https://github.com/$REPO/releases/tag/$tag"
