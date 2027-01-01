#!/usr/bin/env bash
# Проверка локального хранилища дизайн-ресурсов (не в git, лицензии Apple).
# Ничего не качает и не меняет — только показывает, что есть на диске.
set -u
ROOT="${ASSETS_ROOT:-/workspace/apple-resources}"

if [ ! -d "$ROOT" ]; then
  echo "НЕТ: $ROOT"
  echo "Ресурсы не восстановлены. Список и ссылки — docs/IOS27_STYLE.md §12."
  exit 1
fi

echo "Хранилище: $ROOT ($(du -sh "$ROOT" | cut -f1))"
printf '%-58s %10s  %s\n' "ПУТЬ" "РАЗМЕР" "СОСТОЯНИЕ"

check() {
  local rel="$1" what="$2"
  local p="$ROOT/$rel"
  if [ -e "$p" ]; then
    printf '%-58s %10s  есть   %s\n' "$rel" "$(du -sh "$p" | cut -f1)" "$what"
  else
    printf '%-58s %10s  НЕТ    %s\n' "$rel" "-" "$what"
  fi
}

check sf-pro/SF-Pro.dmg                        "дистрибутив SF Pro"
check sf-pro/fonts                             "47 шрифтов SF Pro"
check sf-symbols/SF-Symbols-27.dmg             "дистрибутив SF Symbols 27"
check sf-symbols/metadata                      "plists символов (9723 имени)"
check apple-icon-templates                     "iOS 27 Icon Templates + распаковка"
check figma-ios27/ios-ipados-27-community.json "REST-выгрузка кита iOS 27"
check figma-ios27/app-icon-template-ios27.json   "REST-выгрузка шаблона иконок"
check fonts-subset                             "субсеты SF Pro для APK"
check reference-screens                      "эталонные скриншоты (приоритет)"
check derived                                  "рендеры PSD для замеров"
check README.md                                "инвентаризация и правила"

echo
echo "Шрифты в APK: $(ls "$ROOT"/fonts-subset/*.ttf 2>/dev/null | wc -l) файлов, $(du -sh "$ROOT/fonts-subset" 2>/dev/null | cut -f1)"
