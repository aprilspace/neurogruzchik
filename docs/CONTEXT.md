# Контекст проекта «Нейрогрузчик»

Актуально на 2026-12-20 (сессия доработки v0.2).

## 1. Назначение и стек

Standalone Android-приложение для комплектовщика рулонов ткани, работающего пешком.
Rust + Slint (`backend-android-activity-06`, `NativeActivity`), без Kotlin/Java/JNI и Gradle.
APK собирается `cargo-apk2` на GitHub Actions. Package ID `com.aprilspace.neurogruzchik`,
minSdk 26 (Android 8.0), targetSdk 35, ABI `arm64-v8a`, метка «Нейрогрузчик».

Репозиторий: https://github.com/aprilspace/neurogruzchik (публичный, владелец `aprilspace`).

## 2. Структура

| Путь | Что это |
|---|---|
| `core/src/model.rs` | Модели: `Roll`, `Location`, `Container`, `Territory`, `Task`, `HistoryEntry`, `Settings`, `RollStatus` (на месте / резерв / собирается / выдан / перемещён) |
| `core/src/territory.rs` | Примерная схема: 15 узлов, 20 рёбер, 10 контейнеров (К01–К04 низ, К05–К08 верх по лестнице, К09 маленький — куча, К10 отдельный) |
| `core/src/route.rs` | `WalkGraph::build`, Дейкстра (веса ≥ 0, защита от зацикливания), Хелд–Карп до 14 точек / эвристика, учёт `inside_climbs` |
| `core/src/board.rs` | Операции над рулонами/заданиями: `add_roll`, `new_roll_id`, `move_roll`, `change_status`, `create_task`, `add_items_to_task`, `remove_item_from_task`, `mark_collected`, `finish_task` (идемпотентно), `reopen_task`, `route_for_task`, `export_json`, `import_json` + `normalize` |
| `core/src/storage.rs` | SQLite (rusqlite) хранение `Board` |
| `core/src/lib.rs` | Реэкспорт, `now_ts`, `seed_territory`, `demo_rolls` |
| `app/ui/app.slint` | Slint-интерфейс |
| `app/src/lib.rs` | Контроллер `AppState`/`Controller` (связывает UI и ядро) |
| `app/Cargo.toml` | Метаданные Android (`package.metadata.android`), Slint 1.19.1, cargo-apk2 |
| `proto/` | Минимальный прототип сборки, в релиз не входит |
| `.github/workflows/android-app.yml` | CI: тесты, APK, проверки, Release |
| `docs/qa/` | Отчёты внешнего QA-агента (2 контрольные точки) |

## 3. Собранное окружение и как работать

- Пользователь: Windows + OpenHands Agent Canvas. Локально нет Git, Rust/Cargo, Android
  SDK/NDK, Gradle, ADB, Docker. Всё, что нужно, делается через GitHub REST API (файлы,
  коммиты, запуск workflow, скачивание артефактов) и GitHub Actions.
- `GITHUB_TOKEN` доступен агенту как секрет. Прав на запись в `aprilspace/neurogruzchik`
  достаточно (коммиты через API, workflow_dispatch, релизы).
- Ранее в локальном окружении использовался переносимый Rust (`C:\Apps\w64devkit`,
  `~/.cargo/bin`, `winlibs` для линковки) для `cargo test`/`cargo check`. Если его нет —
  проверять в CI.
- Вспомогательные локальные скрипты (не входят в репозиторий): `ghapi.py` (обёртка над
  GitHub REST API), `push_repo.py` и др. в корне рабочей папки проекта.

## 4. Подпись и релизы

- Постоянный ключ: PKCS12, RSA 2048, `CN=NeuroGruzchik Release`. Хранится в секретах
  репозитория: `ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD`.
- Workflow `android-app.yml`:
  - push в `main` при изменениях `app/**`, `core/**`, workflow → сборка без релиза;
  - `workflow_dispatch` с `publish_release=true` → проверка постоянного ключа, перестановка
    тега на собранный коммит, `softprops/action-gh-release` (overwrite_files), ассеты
    `neurogruzchik-arm64-v8a.apk` и `SHA256SUMS.txt`.
- Проверки APK в CI: `aapt2 dump badging` (package id, `native-code: 'arm64-v8a'`),
  `apksigner verify` + `CN=NeuroGruzchik Release` для постоянного ключа.
- `softprops/action-gh-release` не двигает уже существующий тег — добавлен явный шаг
  `git tag -f` + `git push --force origin refs/tags/<tag>`.
- Удаление тега через API превращает связанный Release в draft с url `untagged-...`;
  пришлось вручную PATCH-ить релиз (`tag_name`, `draft: false`). Не повторять без нужды.

## 5. История релизов

| Версия | Коммит | APK | Статус |
|---|---|---|---|
| v0.1.0 | bf825f35 (первично 95aee6c) | 7 771 000 Б, sha256 `ccafaa4f…` | Опубликован, постоянная подпись; содержит исправления QA (C2, C4, C5, M1..M7) |

- Тег `v0.1.0` указывает на `bf825f3` (после перестановки вручную). Старый `v1.0.0` с
  временным ключом и его тег удалены.
- В `v0.1.0` вошёл инкремент: удаление рулона из задания, подсветка контейнеров маршрута
  на карте, кнопка «Снять все отметки».

## 6. Контроль качества

Внешний QA-агент (отдельная беседа Agent Canvas) провёл аудит контрольной точки 1 и выдал
вердикт **NOT READY** (отчёты — `docs/qa/qa_report_1.md`, `docs/qa/qa_report_2.md`).

- Critical:
  - C2 — порча статусов через завершённые задания (исправлено: `finish_task` идемпотентно,
    `reopen_task` с гардом, запрет правок в завершённом задании, `done_task_is_immutable`);
  - C4 — паника при импорте JSON с пустыми `containers` / отсутствии контейнера
    (исправлено: валидация/нормализация `import_json`, безопасный доступ в UI);
  - C5 — бесконечный цикл Дейкстры при отрицательных рёбрах (исправлено: веса ≥ 0,
    защита от зацикливания).
- Major (исправлено в v0.1.0): M1 — потеря несохранённых полей карточки при перемещении/смене
  статуса; M2 — уникальность ID рулона; M3 — CI: запрет релиза с временным ключом, реальные
  проверки badging/сертификата, исправлен ключ кэша; M4 — дублирующее ребро карты;
  M5 — safe-area-insets в корневом layout; M7 — учёт `inside_climbs` в минутах.
- Тесты ядра на v0.1.0: 20 unit + 1 интеграционный, всё зелёное.

## 7. Реакция пользователя на v0.1.0 (запуск на реальном телефоне)

- Интерфейс перегружен и неудобен для повседневной работы.
- Нужны два режима: Рабочий (просто, крупно, минимум кнопок) и Эксперт (территория,
  расстояния, редактор контейнеров/стеллажей, параметры маршрутизации, бэкапы).
- Нужна большая кнопка «Добавить рулон» с графическим выбором места
  (группа → контейнер → схема стеллажа: секция × уровень; для маленького — куча).
- Нужна простая кнопка «Забрал» (везде: карточка, список, задание, ячейка стеллажа) и отмена.
- **На реальном телефоне интерфейс накладывается на системные элементы Android** (статус-бар,
  вырез камеры, нижняя навигация/жесты). Требуется исправить через реальные Window Insets /
  Safe Areas, а не постоянным отступом.
- Дизайн: современный, читаемый, крупные кнопки, удобство одной рукой, минимум переходов.
- Архитектуру (Rust + Slint, ядро, SQLite, алгоритмы) сохранить.

## 8. Технические заметки по Android insets (проверено по исходникам Slint 1.19.1)

- Крейт `i-slint-backend-android-activity` (1.19.1) регистрирует в Java-хелпере
  `SlintAndroidJavaHelper` слушатель `OnApplyWindowInsetsListener` (API ≥ 30) или
  `OnGlobalLayoutListener` (API < 30).
- `safeArea = Insets.max(WindowInsets.Type.systemBars(), WindowInsets.Type.displayCutout())`
  из `WindowManager.getCurrentWindowMetrics()`; значения передаются в Rust через
  `set_insets` → `update_window_insets` → `WindowInner::set_window_item_safe_area`.
- В Slint это свойство окна `root.safe-area-insets` (EdgeInsets / Edges: top, bottom, left,
  right) — его и нужно использовать в корневом контейнере:
  `x: root.safe-area-insets.left; y: root.safe-area-insets.top;`
  `width: root.width - ...left - ...right; height: root.height - ...top - ...bottom;`
- Клавиатура: IME inset (`WindowInsets.Type.ime()`) передаётся в
  `set_window_item_virtual_keyboard`; Slint `Flickable`/`ScrollView` учитывает
  `virtual_keyboard` при расчёте области. Дополнительно в `Cargo.toml` задать
  `window_soft_input_mode = "adjustResize"`.
- Важно: `safe-area-insets` в Slint заполняется, когда окно не в `fullscreen` режиме.
  Не включать fullscreen.
- Тема: `Theme.DeviceDefault.NoActionBar` (без ActionBar, фон окна тёмный).
