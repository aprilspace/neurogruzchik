#!/usr/bin/env bash
# Скачивает libonnxruntime.so из официальных артефактов Microsoft (Maven Central)
# и кладёт туда, откуда его забирает сборка. Числа и обоснование — docs/CONTEXT.md §0.6.
#
#   scripts/fetch_ort_android.sh            # arm64 для APK -> app/ort-libs/arm64-v8a/
#   scripts/fetch_ort_android.sh --host     # linux-x64 для тестов -> ~/.cache/ort-host/
#
# Идемпотентен: если файл уже на месте и хеш совпал, ничего не качает.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 1
. scripts/dev_env.sh >/dev/null 2>&1

VERSION=1.31.1
ANDROID_SHA=46e0c16cd515c62a1dd6c5994448b5413705478354bc20a756a5a82634c3ca03
MODE=android
[ "${1:-}" = "--host" ] && MODE=host

fetch() {
  local url="$1" dest="$2" member="$3" sha="$4"
  if [ -f "$dest" ] && [ "$(sha256sum "$dest" | cut -d' ' -f1)" = "$sha" ]; then
    echo "уже на месте: $dest"
    return 0
  fi
  local tmp archive
  tmp=$(mktemp -d) || exit 1
  archive="$tmp/artifact"
  echo "скачиваю $url"
  if ! curl -sSfL --max-time 600 -o "$archive" "$url"; then
    echo "не удалось скачать $url" >&2
    rm -rf "$tmp"
    return 1
  fi
  mkdir -p "$(dirname "$dest")"
  if ! python3 - "$archive" "$member" "$dest" <<'PY'
import shutil, sys, zipfile
archive, member, dest = sys.argv[1:4]
with zipfile.ZipFile(archive) as z, z.open(member) as src, open(dest, "wb") as out:
    shutil.copyfileobj(src, out)
PY
  then
    echo "в артефакте нет $member" >&2
    rm -rf "$tmp"
    return 1
  fi
  rm -rf "$tmp"
  local got
  got=$(sha256sum "$dest" | cut -d' ' -f1)
  if [ -n "$sha" ] && [ "$got" != "$sha" ]; then
    echo "хеш не совпал: $got, ожидался $sha" >&2
    return 1
  fi
  echo "готово: $dest ($(stat -c%s "$dest") байт, sha256 $got)"
}

if [ "$MODE" = host ]; then
  DEST="$HOME/.cache/ort-host/libonnxruntime.so"
  fetch "https://repo1.maven.org/maven2/com/microsoft/onnxruntime/onnxruntime/${VERSION}/onnxruntime-${VERSION}.jar" \
    "$DEST" "ai/onnxruntime/native/linux-x64/libonnxruntime.so" "" || exit 1
  echo "ORT_DYLIB_PATH=$DEST"
else
  DEST="app/ort-libs/arm64-v8a/libonnxruntime.so"
  fetch "https://repo1.maven.org/maven2/com/microsoft/onnxruntime/onnxruntime-android/${VERSION}/onnxruntime-android-${VERSION}.aar" \
    "$DEST" "jni/arm64-v8a/libonnxruntime.so" "$ANDROID_SHA" || exit 1
fi
