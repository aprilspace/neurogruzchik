#!/usr/bin/env bash
# Локальная Android-среда без root: JDK 17, SDK/NDK, keystore для подписи.
# Ставится на постоянный том (/workspace/.build/android), не в $HOME: overlay
# контейнера теряется при перезапуске, и SDK пришлось бы ставить заново.
set -uo pipefail

. "$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")" && pwd)/persist_env.sh"
ROOT="${ANDROID_LOCAL_ROOT:-$PERSIST_ROOT/android}"
SDK="$ROOT/sdk"
NDK_VERSION="${ANDROID_NDK_VERSION:-30.0.16248370}"

mkdir -p "$ROOT"

if [ ! -x "$ROOT/jdk/bin/java" ]; then
  echo "== JDK 17"
  curl -sSL -o "$ROOT/jdk.tar.gz" \
    "https://api.adoptium.net/v3/binary/latest/17/ga/linux/x64/jdk/hotspot/normal/eclipse" || exit 1
  mkdir -p "$ROOT/jdk"
  tar xzf "$ROOT/jdk.tar.gz" -C "$ROOT/jdk" --strip-components=1 || exit 1
  rm -f "$ROOT/jdk.tar.gz"
fi

if [ ! -x "$SDK/cmdline-tools/latest/bin/sdkmanager" ]; then
  echo "== Android command-line tools"
  curl -sSL -o "$ROOT/cmdline.zip" \
    "https://dl.google.com/android/repository/commandlinetools-linux-11076708_latest.zip" || exit 1
  python3 -c "import zipfile,sys; zipfile.ZipFile(sys.argv[1]).extractall(sys.argv[2])" \
    "$ROOT/cmdline.zip" "$ROOT/sdk-tmp" || exit 1
  mkdir -p "$SDK/cmdline-tools"
  mv "$ROOT/sdk-tmp/cmdline-tools" "$SDK/cmdline-tools/latest"
  rm -rf "$ROOT/sdk-tmp" "$ROOT/cmdline.zip"
  chmod +x "$SDK"/cmdline-tools/latest/bin/*
fi

export JAVA_HOME="$ROOT/jdk"
export ANDROID_HOME="$SDK"
export ANDROID_SDK_ROOT="$SDK"
export ANDROID_NDK_HOME="$SDK/ndk/$NDK_VERSION"
export ANDROID_NDK_ROOT="$ANDROID_NDK_HOME"
export NDK_HOME="$ANDROID_NDK_HOME"
export PATH="$JAVA_HOME/bin:$SDK/platform-tools:$PATH"

if [ ! -d "$ANDROID_NDK_HOME" ] || [ ! -d "$SDK/platforms/android-35" ]; then
  echo "== SDK packages (platform 35, build-tools 35, NDK $NDK_VERSION)"
  yes | "$SDK/cmdline-tools/latest/bin/sdkmanager" --sdk_root="$SDK" --licenses >/dev/null 2>&1
  "$SDK/cmdline-tools/latest/bin/sdkmanager" --sdk_root="$SDK" \
    "platform-tools" "platforms;android-35" "build-tools;35.0.0" "ndk;$NDK_VERSION" || exit 1
fi

# Подпись. Ключей для APK два и оба не здесь: постоянный CN=NeuroGruzchik Release
# (секреты GitHub либо переменные окружения для scripts/local_apk.sh) и ничего больше.
# android_env.sh ключей не создаёт: APK собирается только scripts/local_apk.sh или CI,
# оба пути отказываются работать без постоянного ключа.
# Кросс-компилятор для C/C++ зависимостей (camera-rs собирает свой NDK-мост):
# без CC/CXX cargo check под android падает на build-script крейта.
TC="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin"
export CC_aarch64_linux_android="$TC/aarch64-linux-android26-clang"
export CXX_aarch64_linux_android="$TC/aarch64-linux-android26-clang++"
export AR_aarch64_linux_android="$TC/llvm-ar"
export CXXSTDLIB_aarch64_linux_android=c++_static
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$TC/aarch64-linux-android26-clang"

echo "Android env ready: JAVA_HOME=$JAVA_HOME ANDROID_HOME=$ANDROID_HOME NDK=$NDK_VERSION"
