#!/usr/bin/env bash
# Локальная сборка релизного APK (arm64-v8a) без GitHub Actions.
# Результат копируется в ~/build/dist/ вместе с SHA256.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 1
. scripts/dev_env.sh >/dev/null 2>&1
. scripts/android_env.sh || exit 1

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
