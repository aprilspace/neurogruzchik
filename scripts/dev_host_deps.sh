#!/usr/bin/env bash
# Хост-зависимости для тестов без root: в контейнере нет pkg-config,
# но нужен fontconfig (его тянет slint через fontique).
# Делаем минимальный shim pkg-config и симлинк на системную библиотеку.
set -u

. "$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")" && pwd)/persist_env.sh"
ROOT="${HOST_DEPS_DIR:-$PERSIST_ROOT/host-deps}"
BIN="$ROOT/bin"; LIB="$ROOT/lib"; INC="$ROOT/include"
mkdir -p "$BIN" "$LIB" "$INC"

if [ ! -x "$BIN/pkg-config" ]; then
  cat > "$BIN/pkg-config" <<SHIM
#!/bin/sh
# Минимальный pkg-config: отвечает только про fontconfig.
for a in "\$@"; do
  case "\$a" in
    --modversion) echo "2.13.1"; exit 0 ;;
    --exists) exit 0 ;;
  esac
done
out=""
for a in "\$@"; do
  case "\$a" in
    --cflags) out="\$out -I$INC" ;;
    --libs) out="\$out -L$LIB -lfontconfig" ;;
  esac
done
echo "\$out"
exit 0
SHIM
  chmod +x "$BIN/pkg-config"
fi

if [ ! -e "$LIB/libfontconfig.so" ]; then
  target=$(ldconfig -p 2>/dev/null | awk '/libfontconfig\.so\.1 /{print $NF; exit}')
  [ -n "$target" ] && ln -sf "$target" "$LIB/libfontconfig.so"
fi

export PATH="$BIN:$PATH"
export PKG_CONFIG_PATH="$ROOT/lib/pkgconfig:${PKG_CONFIG_PATH:-}"
export LIBRARY_PATH="$LIB:${LIBRARY_PATH:-}"
echo "хост-зависимости: pkg-config shim + fontconfig в $ROOT"
