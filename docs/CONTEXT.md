# Контекст проекта «Нейрогрузчик»

Актуально на 2026-12-23 (v0.6.1: ручной поворот кадра убран, ориентация только
автоматическая; см. §0 и `docs/PLAN.md`).

## 0. Принципы продукта (от владельца, обязательны)

1. **Программа делает работу за пользователя.** Никогда не заставлять человека делать
   то, что можно сделать программно. Кнопки и шаги, перекладывающие ручную работу на
   пользователя, — дефект. Прямое требование по сканеру: «текст должен сканироваться
   автоматически под любым углом, кнопки "Повернуть" быть не должно».
2. **Минимальное потребление CPU и оперативной памяти.** Приложение должно работать на
   самых слабых смартфонах, существующих в мире, — но без потери функциональности ради
   оптимизации: сначала полная функция, затем её дешёвая реализация.
3. **Качество работы — самый главный приоритет.** Правильный результат важнее сроков,
   экономии ресурсов и «и так сойдёт».
4. **Быстродействие очень важно, особенно на слабых устройствах.** Тяжёлое (OCR,
   маршрут, БД, экспорт) — вне UI-потока, с ограничением частоты и понятным статусом;
   интерфейс не должен ждать.
5. **Функцию вызывают из того окна, где она нужна.** Если у задания есть маршрут и
   анимация, их можно запросить прямо из окна с заданием, не гуляя по меню и не
   повторяя построение. Прямое требование владельца (23.12.2026): «должна быть
   возможность вызвать Анимированный маршрут из окон с заданием». Сейчас (v0.6.1)
   анимация живёт только на экране 6 «Карта склада» и только при уже построенном
   маршруте — это отклонение закрывает задача v0.6.2 (`docs/PLAN.md`).

## 1. Назначение и стек

Standalone Android-приложение для комплектовщика роликов ткани, работающего пешком.
Rust + Slint (`backend-android-activity-06`, `NativeActivity`), без Java/Kotlin-кода
приложения и без Gradle. JNI — только системные вызовы Android (`app/src/android_glue.rs`).
APK собирается `cargo-apk2` на GitHub Actions. Package ID `com.aprilspace.neurogruzchik`,
minSdk 26 (Android 8.0), targetSdk 35, ABI `arm64-v8a`, метка «Нейрогрузчик».

Репозиторий: https://github.com/aprilspace/neurogruzchik (публичный, владелец `aprilspace`).

## 2. Структура

| Путь | Что это |
|---|---|
| `core/src/model.rs` | Модели: `Roll`, `Location`, `Container`, `Territory`, `Task`, `HistoryEntry`, `Settings`, `RollStatus` (на месте / резерв / собирается / выдан / перемещён) |
| `core/src/territory.rs` | Примерная схема: 15 узлов, 20 рёбер, 10 контейнеров (К01–К04 низ, К05–К08 верх по лестнице, К09 маленький — куча, К10 отдельный) |
| `core/src/route.rs` | `WalkGraph::build`, Дейкстра (веса ≥ 0, защита от зацикливания), Хелд–Карп до 14 точек / эвристика, учёт `inside_climbs` |
| `core/src/board.rs` | Операции над роликами/заданиями: `add_roll`, `new_roll_id`, `move_roll`, `change_status`, `create_task`, `add_items_to_task`, `remove_item_from_task`, `mark_collected`, `finish_task` (идемпотентно), `reopen_task`, `route_for_task`, `export_json`, `import_json` + `normalize` |
| `core/src/storage.rs` | SQLite (rusqlite) хранение `Board` |
| `core/src/lib.rs` | Реэкспорт, `now_ts`, `seed_territory`, `demo_rolls` |
| `app/ui/app.slint` | Slint-интерфейс |
| `app/src/lib.rs` | Контроллер `AppState`/`Controller` (связывает UI и ядро) |
| `app/Cargo.toml` | Метаданные Android (`package.metadata.android`), Slint 1.19.1, cargo-apk2 |
| `proto/` | Минимальный прототип сборки, в релиз не входит |
| `.github/workflows/android-app.yml` | CI: тесты, APK, проверки, Release |
| `docs/qa/` | Отчёты внешнего QA-агента (2 контрольные точки) |

## 3. Собранное окружение и как работать

- Пользователь: Windows + OpenHands Agent Canvas; Git есть (`C:\Program Files\Git\cmd\git.exe`).
  Локально нет Rust/Cargo, Android SDK/NDK, Gradle, ADB, Docker — APK собирается только в CI.
  Работа возможна и из Linux-сандбокса OpenHands (там есть git, gh, python, node; Rust и NDK —
  нет, APK тоже только в CI).
- `GITHUB_TOKEN` (токен установленного GitHub App) даёт **только чтение**: clone, релизы,
  логи CI. Для записи (push, ветки, релизы) нужен отдельный PAT с правом Contents: write,
  который лежит в секрете окружения `OpenHandsCloudFreeDeepSeek`. Глобальный
  `credential.helper` OpenHands перекрывает PAT, поэтому push делается со сбросом цепочки:
  `git -c credential.helper= -c credential.helper='!f() { echo "username=aprilspace";
  echo "password=$OpenHandsCloudFreeDeepSeek"; }; f' push origin main`.
- Независимый QA запускается `scripts/qa_launch.py` (изолированный git worktree на точном
  SHA). Скрипт сам находит Agent Server и ключ, при необходимости наследует LLM-доступ из
  локального состояния сервера — подробности в `docs/QA_PROCESS.md`.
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

## Релиз v0.6.0

- Тег `v0.6.0` → коммит `9dee9fc` (annotated tag `ed3898d`).
- Release: https://github.com/aprilspace/neurogruzchik/releases/tag/v0.6.0
  (`neurogruzchik-arm64-v8a.apk`, 20 370 372 байта,
  SHA256 `88e24ef82d26e9755a93bb3135152e8abd7b0e0fc0e0791e0f3bfc583ae8616b`).
- APK подписан постоянным ключом `CN=NeuroGruzchik Release` (в логе CI
  «Using PERMANENT release signing keystore»), обновление поверх v0.5.0 работает.
- QA: `docs/qa/v0.6.0-qa-1.md` (NOT READY, 2 Critical + 8 Major → исправлено в `3c0ee64`),
  `docs/qa/v0.6.0-qa-2.md` (исправления подтверждены, остался 1 Major — подпись участка
  анимации, исправлен в `9dee9fc`).
- `workflow_dispatch` и Releases API недоступны токену сандбокса (403), поэтому Release
  создан через `POST /releases` токеном git-credential владельца, ассеты — через
  `uploads.github.com`.

## 5. История релизов

| Версия | Коммит | APK | Статус |
|---|---|---|---|
| v0.1.0 | bf825f35 (первично 95aee6c) | 7 771 000 Б, sha256 `ccafaa4f8e9aae3088948c48d1cd52ba1d2d984e91d7475f5f85c9de9e480575` | Опубликован, постоянная подпись; содержит исправления QA (C2, C4, C5, M1..M7) |
| v0.2.0 | 592f4af7 (push-CI `50588135630` success, release-CI `50588682155` success) | 7 967 608 Б, sha256 `fdeb1c84a7cfd12862fe6103313af89beda243b3c6e4db81faa2d290ab152bc3` | Опубликован (draft=false), тег `v0.2.0` → `592f4af7`; переработанный UI (режимы, графический мастер места, «Забрал»+отмена, интерактивная карта/стеллаж, safe areas Android); APK и SHA256SUMS совпадают |

### v0.2.0 — что вошло и как проверено

- Код: `app/ui/app.slint` (переписан), `app/src/lib.rs` (переписан), `app/Cargo.toml`
  (версия 0.2.0; theme `Theme.DeviceDefault.NoActionBar`; `window_soft_input_mode="adjustResize"`;
  `config_changes="orientation|keyboardHidden|screenSize|smallestScreenSize|screenLayout|density|uiMode"`),
  `core/Cargo.toml` (0.2.0), `core/src/board.rs` (`take_roll`, `undo_take_roll`, `TakeUndo`,
  2 новых теста), `core/src/lib.rs` (реэкспорт `TakeUndo`), `app/Cargo.lock`.
- Workflow `.github/workflows/android-app.yml`:
  - выбор подписанного APK: `app/target/release/apk/neurogruzchik.apk`, fallback
    `find app/target -name '*.apk' ! -name '*unaligned*'`, ошибка, если файла нет;
  - `workflow_dispatch` получил вход `release_tag` (default `v0.2.0`), job env `RELEASE_TAG`;
  - шаг тега использует `$RELEASE_TAG`; `action-gh-release` получает `tag_name`/`name`/body
    с версией; описание релиза v0.2 обновлено.
- Проверки релизного APK (из лога рана `50588682155` и локального разбора бинарного манифеста):
  - `found: app/target/release/apk/neurogruzchik.apk`;
  - `package: name='com.aprilspace.neurogruzchik' versionName='0.2.0' versionCode='16777728'`;
  - `native-code: 'arm64-v8a'`, состав APK: `lib/arm64-v8a/libneurogruzchik.so`, 5 mipmap-иконок;
  - `apksigner verify`: `Verifies`, `V3.0 Signer certificate DN: C=RU, L=Moscow, OU=Dev, O=NeuroGruzchik, CN=NeuroGruzchik Release` (SIGNING_KEY: permanent);
  - AndroidManifest: `windowSoftInputMode=0x10` (adjustResize), `configChanges=0x1fa0`,
    theme resource `0x01030129`, minSdk 26, targetSdk 35;
  - в строковых литералах `.so` есть «Забрал», «Эксперт», «Добавить ролик», «Изменить место»,
    «Новый ролик», «Новое место ролика», «Переместить сюда», «Создать задание из отмеченных» и др.
- Ассеты Release `v0.2.0`: `neurogruzchik-arm64-v8a.apk` (7 967 608 Б, sha256
  `fdeb1c84…152bc3`), `SHA256SUMS.txt` (94 Б, содержит тот же sha256). Скачанный из релиза APK
  побайтово совпал с артефактом push-рана.
- Заметка на будущее: `action-gh-release` при существующем теге может не двигать тег —
  шаг `git tag -f` + `git push --force` это решает; тег `v0.2.0` создавался впервые.
- Локальные бэкапы прежней версии UI (не в репозитории): `app/ui/app.slint.v1.bak`,
  `app/src/lib.rs.v1.bak`.

- Тег `v0.1.0` указывает на `bf825f3` (после перестановки вручную). Старый `v1.0.0` с
  временным ключом и его тег удалены.
- В `v0.1.0` вошёл инкремент: удаление ролика из задания, подсветка контейнеров маршрута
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
  статуса; M2 — уникальность ID ролика; M3 — CI: запрет релиза с временным ключом, реальные
  проверки badging/сертификата, исправлен ключ кэша; M4 — дублирующее ребро карты;
  M5 — safe-area-insets в корневом layout; M7 — учёт `inside_climbs` в минутах.
- Тесты ядра на v0.1.0: 20 unit + 1 интеграционный, всё зелёное.

## 7. Реакция пользователя на v0.1.0 (запуск на реальном телефоне)

- Интерфейс перегружен и неудобен для повседневной работы.
- Нужны два режима: Рабочий (просто, крупно, минимум кнопок) и Эксперт (территория,
  расстояния, редактор контейнеров/стеллажей, параметры маршрутизации, бэкапы).
- Нужна большая кнопка «Добавить ролик» с графическим выбором места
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

## v0.3.0 - исправления UI и рабочие задания

- Прокрутка экранов «Ролики» и «Задания»: содержимое экранов перенесено прямо
  в `VerticalLayout` внутри `ScrollView` (высота содержимого считается по layout,
  прокрутка работает на всех экранах). У `RackGrid` заданы `x`/`y` у `FlexboxLayout`,
  чтобы избежать binding loop.
- «Рулоны» переименованы в «Ролики» во всём приложении, документации и workflow.
- Стандартные названия контейнеров: 1-й, 2-й, 3-й, 4-й (1 этаж), 5-й, 6-й, 7-й, 8-й
  (2 этаж), 9-й - Микро-Чашкин (маленький, куча), 10-й - Чашкин (отдельный).
  Старые названия из сохранённой базы мигрируются автоматически
  (`territory::migrate_legacy_names`). В интерфейсе и маршруте показываются имена,
  а не коды К01..К10.
- Карта склада: переключатель этажей «1 этаж» / «2 этаж» - на карте показываются
  только контейнеры выбранного этажа, поэтому нижние контейнеры не перекрываются
  верхними и на них можно нажать.
- Задания: кнопка «+ Добавить ролики в задание» на экране задания открывает
  список роликов (экран 11) с поиском и кнопками «Добавить»/«Убрать»; новое
  задание без отмеченных роликов сразу открывает этот список.
- Камера для добавления ролика (сканирование в реальном времени) запланирована:
  см. `docs/PLAN.md` и `docs/IDEAS.md`.

## v0.4.0 — сканирование этикеток камерой и офлайн-OCR

- Новые модули приложения: `app/src/scanner.rs` (состояние и логика сканера),
  `app/src/ocr.rs` (OCR-воркер в отдельном потоке), `app/src/camera.rs` (камера),
  `app/src/photo.rs` (фото/галерея), `app/src/android_glue.rs` (разрешения JNI).
- Ядро: `core/src/label.rs` (`neurocore::label`) — разбор/склейка строк этикетки:
  ткань, цвет, метраж (м / метры / см), партия; тесты в `label::tests::*`.
- OCR: `pure-onnx-ocr 0.3.2` (tract-onnx 0.23.12) + PP-OCRv6 tiny ONNX модели
  в `app/models/` (`include_bytes!`/`include_str!`, ~4.3 МБ). Кириллический
  распознаватель `ppocrv6_tiny_rec_cyrillic.onnx`.
- Камера: `camera-rs 0.5.1` (только на Android: `backend-camera2`, `runtime-tokio`,
  `blocking`, `convert-rgb`); NDK-мост Camera2 собирается `cc` в build-script крейта;
  в CI нужен NDK r30 (`ANDROID_NDK_HOME`/`ROOT` уже заданы workflow).
- Разрешения Android: `CAMERA`, `READ_MEDIA_IMAGES`, `READ_EXTERNAL_STORAGE`;
  `android.hardware.camera` — `required=false`. Runtime-запрос — через JNI к
  `Activity.requestPermissions` (`android_glue.rs`); для запроса используется
  `AndroidApp::run_on_java_main_thread`.
- `app/Cargo.toml`: добавлены зависимости `pure-onnx-ocr`, `image`, а для Android —
  `camera-rs`, `jni 0.21`. Версии `core/app` подняты до 0.4.0.
- Локальная проверка: `cargo test` в `core` — 51 юнит-тест ядра + 1 интеграционный;
  `cargo check` приложения на хосте компилируется (warnings); Android-модули камеры
  и JNI проверены отдельным пробником `android_probe` под `aarch64-linux-android`.
  Полная Android-сборка `i-slint-backend-android-activity` локально требует Android
  SDK (platforms/android.jar + javac/d8) — выполняется в CI (`cargo-apk2`).

## Факты, важные для замечаний заказчика (23.12.2026)

Список задач и критерии приёмки — в `docs/PLAN.md`. Здесь только то, что определяет
объём работ и подводные камни.

**Геометрия схемы.** `Container` хранит `x, y, w, h` и `entrance_node`; ориентация
выражена соотношением сторон (узкий торец 20 к складу, вытянутая сторона 36 от
склада). `set_container_position` (`core/src/model.rs`) после перемещения вызывает
`Territory::sync_entrance` — узел входа встаёт на середину грани, ближайшей к складу,
поэтому маршрут привязан к контейнеру, а не к точке. Между контейнерами ряда проходов
нет, обход только через торцы (`JL`, `JR`, `JB`, `J2`).

**Миграция схемы.** Территория лежит в SQLite в `meta.territory` целиком
(`core/src/storage.rs::load_board`). У `Territory` есть `schema_version` (текущая — 2,
константа `territory::SCHEMA_VERSION`). При загрузке старой версии: схема заменяется новой целиком только если пользователь
ничего не менял (`is_legacy_default`: размеры 36×20, все 20 рёбер на старых метрах,
нет закрытых проходов, настройки по умолчанию). Если расстояния, проходы или
настройки правились — геометрия и значения сохраняются, только подтягиваются входы
(`schema_replaced=false`). Флаг
`Storage::schema_migrated` даёт тост при старте. Кнопка «Сбросить схему к стандартной» —
на карте в режиме эксперта.

**Маршрут.** `build_route` (`core/src/route.rs`) ходит по графу `MapNode`/`MapEdge`:
веса — `MapEdge.distance_m`, порядок — Дейкстра + Хелд–Карп, штрафы за подъём/спуск
из `Settings`. `Route::map_path` — узлы обхода от склада через остановки обратно;
по нему строятся линия на карте и зацикленная анимация. Приложение помнит источник
маршрута (`RouteSrc::Task` / `RouteSrc::Rolls`) и пересобирает его после перетаскивания
контейнера и правки расстояний (`Controller::rebuild_route`, `after_territory_change`).

**Анимация маршрута.** Переключатель «Анимация маршрута: включена/выключена» и сама
анимация (`MapCanvas.anim_on`, `root.anim_mx/anim_my/anim_label`) есть только на экране 6
«Карта склада» (`app/ui/app.slint`, блок `if (root.route_cmds != "")`). Из окон с заданием
(3 «Задания», 4 «Задание», 5 «Маршрут», 11 «Ролики для задания») анимированный маршрут
не вызвать — требование принципа 5, задача v0.6.2: кнопка «Анимированный маршрут» в окнах
задания, при отсутствии маршрута он строится сам, карта открывается с включённой
анимацией и с маршрутом именно этого задания, возврат ведёт туда, откуда вызвали.

**Расстояния.** Экран 8: блок «Расстояния от склада» — поле на каждый контейнер
(полный путь от здания до входа, для 5–8 включает лестницу), строка согласованности
«вдоль ряда» и поле «лестница 1 → 2 этаж». Ввод масштабирует рёбра кратчайшего пути
(`set_warehouse_distance_m`), поэтому соседние значения остаются связными. Ниже —
расширенный редактор рёбер (±1/±10, «Закрыть проход»).

**Сканер.** `core/src/scan.rs::ScanAccumulator` копит кадры: голосование по полям,
при равенстве — по уверенности кадра и свежести. `freeze_if_ready` фиксирует только
полный набор при поддержке ≥ 3 кадров; `freeze` — ручная кнопка, работает и на
неполном наборе. После фиксации `apply_update` кадры игнорирует, а `ScannerHub::tick` при
`scan_frozen` вызывает `stop_camera` — камера гаснет и после автофиксации.
Ручная фиксация не затирает введённые или исправленные вручную значения:
заполняются только пустые поля. Метраж округляется до 0,1 м, чтобы шум OCR не плодил варианты.

**OCR и угол (v0.6.1).** Ручного управления поворотом нет вообще: кнопка «Повернуть»
и подсказка удалены из `app/ui/app.slint`, `ScannerHub::rotate`/`rotation_degrees` убраны.
`app/src/ocr.rs::read_label_for`: апскейл кадра при короткой стороне < 700 px, затем полный
круг ориентаций `rotation_order(cached)` — сначала рабочий поворот из `PREFERRED_ROT`,
дальше 0/90/180/270; в каждом положении чтение, при наклоне 4…80° выравнивание по углу
базовой линии (`baseline_angle` + `rotate_arbitrary`) и повторное чтение; берётся лучший
результат по `parse_score` (метраж весит больше). Ранние выходы экономят CPU на слабых
телефонах: второй проход по наклону не делается, если уже набран полный набор
(`FULL_SCORE = 7`), и перебор ориентаций прекращается на полном наборе. Найденный
поворот отдаётся наружу через `ocr::preferred_rotation()`, и камера разворачивает по нему
превью — человек видит этикетку так же, как её читает OCR (`app/src/camera.rs`,
`image_ops::rotate_rgba`). Если детектор не нашёл ни слова ни в одной из четырёх
ориентаций, включается страховка `estimate_skew_deg`: наклон строк оценивается по
профилю проекции тёмных пикселей (кадр уменьшается до 320 px, не больше ~4000 точек,
шаг 3° в диапазоне ±45°), кадр доворачивается и читается заново — это закрывает
сильный наклон и смаз, где OCR-детекция бесполезна. Страховка пробуется не чаще раза
в 1.5 с, а после серии неудач пауза растёт до 12 с (`SKEW_RETRY_MS` →
`skew_retry_delay_ms`): кадр без этикетки не гоняет лишние прогоны OCR.

**Релиз v0.6.1 (24.12.2026).** Тег `v0.6.1` → коммит `6a677de`; APK `neurogruzchik-arm64-v8a.apk`
20 448 196 байт, SHA256 `e0e8355e…`. Публикация прошла через `workflow_dispatch` с
`publish_release=true`, `release_tag=v0.6.1`: CI-шаг «Require independent QA report (READY)»
пропустил релиз только после отчёта `docs/qa/v0.6.1-qa-3.md` (вердикт READY, reviewed_sha
`c542d35`). QA занял три раунда: раунд 1 и 2 дали NOT READY (нерабочая связка guard↔CI SHA,
затем перепутанный `remember_rot`), раунд 3 — READY.

**Кэш ориентации.** `PREFERRED_ROT` — поворот, который OCR считает рабочим; камера
разворачивает по нему превью. Обновляет его только путь камеры: фото из галереи читается
с `remember_rot=false`, иначе снимок с поворотом 90° развернул бы превью камеры. Смена
поворота — только при явном выигрыше (`should_switch_rotation`: полный набор полей,
кэш ничего не дал или выигрыш ≥2 поля), иначе на шумных кадрах превью «прыгало» между
равными вариантами. Пиксельные операции поворота/уменьшения вынесены в
`app/src/image_ops.rs` и покрыты тестами. Качество на реальных фото ещё требует замера
по набору этикеток (v0.7).

**Поля ввода.** В `app/ui/app.slint` все поля — компонент `FieldBox`: постоянная
подпись, единица (`unit`) и пояснение (`hint`); placeholder — только подсказка формата.
Экраны 2, 7, 9, 12 переведены на `FieldBox`; на экране 8 единица «м» стоит рядом с числом.

**Схема на скриншоте заказчика.** Ряд из четырёх контейнеров вплотную теперь стандарт
(`seed_territory`), контейнеры развёрнуты (20×36, вход на узком торце к складу).
Скриншот сделан в v0.5.0 ручным перетаскиванием, поэтому там контейнеры лежат 36×20,
а входы стоят отдельными точками — это и исправлено в v0.6.0.
