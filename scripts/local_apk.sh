#!/usr/bin/env bash
# Локальная сборка релизного APK (arm64-v8a) без GitHub Actions.
# Результат копируется в ~/build/dist/ вместе с SHA256.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 1
. scripts/dev_env.sh >/dev/null 2>&1
. scripts/android_env.sh || exit 1

# Постоянный релизный ключ: если он есть в окружении (те же имена, что в CI),
# локальная сборка подписывается им, а не локальным dev-ключом.
if [ -n "${ANDROID_KEYSTORE_BASE64:-}" ] && [ -n "${ANDROID_KEYSTORE_PASSWORD:-}" ]; then
  KS="${ANDROID_LOCAL_ROOT:-$HOME/build/android}/release-permanent.keystore"
  printf '%s' "$ANDROID_KEYSTORE_BASE64" | base64 -d > "$KS" || exit 1
  export CARGO_APK_RELEASE_KEYSTORE="$KS"
  export CARGO_APK_RELEASE_KEYSTORE_PASSWORD="$ANDROID_KEYSTORE_PASSWORD"
  echo "== подпись постоянным релизным ключом"
fi

bash scripts/fetch_ort_android.sh || exit 1

cd app || exit 1
cargo apk2 build --target aarch64-linux-android --lib --release || exit 1

mkdir -p "$HOME/build/dist"
APK="$HOME/build/neurogruzchik/release/apk/neurogruzchik.apk"
[ -f "$APK" ] || APK="$(find "$HOME/build/neurogruzchik" -name '*.apk' ! -name '*unaligned*' | head -n 1)"
[ -f "$APK" ] || { echo "APK не найден"; exit 1; }
cp "$APK" "$HOME/build/dist/neurogruzchik-arm64-v8a.apk"
APKSIGNER=$(ls -d "$ANDROID_HOME"/build-tools/*/apksigner | sort -V | tail -n 1)
"$APKSIGNER" verify --print-certs "$HOME/build/dist/neurogruzchik-arm64-v8a.apk" | head -5
(cd "$HOME/build/dist" && sha256sum neurogruzchik-arm64-v8a.apk | tee SHA256SUMS.txt)
echo "APK: $HOME/build/dist/neurogruzchik-arm64-v8a.apk"
