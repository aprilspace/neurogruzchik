#!/usr/bin/env bash
# Локальная сборка релизного APK (arm64-v8a) без GitHub Actions.
# Результат копируется в ~/build/dist/ вместе с SHA256.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 1

# Абсолютное правило (владелец, 27.12.2026): APK подписывается только ключом
# CN=NeuroGruzchik Release. Проверяем наличие ключа ДО установки Android-среды,
# чтобы отказ не стоил трёх гигабайт скачивания.
if [ -z "${ANDROID_KEYSTORE_PASSWORD:-}" ] ||
   { [ -z "${ANDROID_KEYSTORE_BASE64:-}" ] && [ -z "${ANDROID_KEYSTORE_PATH:-}" ]; }; then
  echo "ОШИБКА: нет постоянного ключа CN=NeuroGruzchik Release." >&2
  echo "Нужен ANDROID_KEYSTORE_BASE64 (или ANDROID_KEYSTORE_PATH) и ANDROID_KEYSTORE_PASSWORD." >&2
  echo "Без него APK не собирается: отладочная подпись запрещена владельцем." >&2
  exit 1
fi

. "$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")" && pwd)/persist_env.sh"
KS_DIR="${ANDROID_LOCAL_ROOT:-$PERSIST_ROOT/android}"
DIST="${DIST_DIR:-$PERSIST_ROOT/dist}"
TARGET="${CARGO_TARGET_DIR:-$PERSIST_ROOT/target}"
mkdir -p "$KS_DIR"
if [ -n "${ANDROID_KEYSTORE_BASE64:-}" ]; then
  KS="$KS_DIR/release-permanent.keystore"
  TMP="$(mktemp "$KS_DIR/release-permanent.XXXXXX")" || exit 1
  if ! printf '%s' "$ANDROID_KEYSTORE_BASE64" | base64 -d > "$TMP" 2>/dev/null ||
     [ ! -s "$TMP" ]; then
    rm -f "$TMP"; echo "ОШИБКА: ANDROID_KEYSTORE_BASE64 не декодируется" >&2; exit 1
  fi
  mv "$TMP" "$KS" || { rm -f "$TMP"; exit 1; }
else
  KS="$ANDROID_KEYSTORE_PATH"
fi

. scripts/dev_env.sh >/dev/null 2>&1
. scripts/android_env.sh || exit 1

if ! "$JAVA_HOME/bin/keytool" -list -keystore "$KS" \
     -storepass "$ANDROID_KEYSTORE_PASSWORD" >/dev/null 2>&1; then
  echo "ОШИБКА: ключ $KS не читается паролем ANDROID_KEYSTORE_PASSWORD" >&2
  exit 1
fi
export CARGO_APK_RELEASE_KEYSTORE="$KS"
export CARGO_APK_RELEASE_KEYSTORE_PASSWORD="$ANDROID_KEYSTORE_PASSWORD"

bash scripts/fetch_ort_android.sh || exit 1

cd app || exit 1
cargo apk2 build --target aarch64-linux-android --lib --release || exit 1

mkdir -p "$DIST"
APK="$TARGET/release/apk/neurogruzchik.apk"
[ -f "$APK" ] || APK="$(find "$TARGET" -name '*.apk' ! -name '*unaligned*' | head -n 1)"
[ -f "$APK" ] || { echo "APK не найден"; exit 1; }
cp "$APK" "$DIST/neurogruzchik-arm64-v8a.apk"
APKSIGNER=$(ls -d "$ANDROID_HOME"/build-tools/*/apksigner | sort -V | tail -n 1)
CERTS="$("$APKSIGNER" verify --print-certs "$DIST/neurogruzchik-arm64-v8a.apk")" || {
  echo "ОШИБКА: APK не проверяется apksigner" >&2; exit 1; }
printf '%s\n' "$CERTS" | head -5
if ! printf '%s' "$CERTS" | grep -q 'CN=NeuroGruzchik Release'; then
  rm -f "$DIST/neurogruzchik-arm64-v8a.apk"
  echo "ОШИБКА: подпись не CN=NeuroGruzchik Release, APK удалён" >&2
  exit 1
fi
(cd "$DIST" && sha256sum neurogruzchik-arm64-v8a.apk | tee SHA256SUMS.txt)
echo "APK: $DIST/neurogruzchik-arm64-v8a.apk"
