---
name: neurogruzchik-protocol
description: Обязательный протокол работы над «Нейрогрузчиком» (Rust + Slint, Android, репозиторий aprilspace/neurogruzchik). Use for ANY task in this repository: читать документацию до кода, проверять доступ на запись через секрет OpenHandsCloudFreeDeepSeek, публиковать каждый этап с проверкой SHA, запускать независимый QA облачной сессией, сдавать отчёт по форме.
triggers:
- /neuro
---

# Протокол «Нейрогрузчик»

## 1. Документация прежде всего

Прочитать целиком `AGENTS.md`, `docs/CONTEXT.md`, `docs/QA_PROCESS.md` и относящиеся
к задаче разделы `docs/PLAN.md`; затем `git log --oneline -5` и `git status -sb`.
В начале работы перечислить, что прочитано. Память прошлой сессии чтение не заменяет.

## 2. Доступ до разработки

`scripts/check_access.sh` — код 0 обязателен до любых изменений кода.

- `$GITHUB_TOKEN` и токен git-credential-helper — один read-only токен. Публичный
  репозиторий читается без прав, поэтому успешный `git ls-remote` не доказывает запись.
- Запись — PAT из секрета `$OpenHandsCloudFreeDeepSeek`:
  `git -c credential.helper= -c credential.helper='!f(){ echo "username=aprilspace"; echo "password=$OpenHandsCloudFreeDeepSeek"; }; f' push origin main`
- `. scripts/dev_env.sh` настраивает цепочку helper и `core.hooksPath`; после него
  работает обычный `git push`.
- Запрещено утверждать, что доступа нет, пока не проверены все способы: helper,
  `GITHUB_TOKEN`, секрет, `push --dry-run`, раздел «Собранное окружение» в
  `docs/CONTEXT.md`. Если проверка не прошла — искать причину, а не повторять команду.

## 3. Публикация

Каждый завершённый логический этап: коммит → `scripts/push_main.sh` → сверка
`git ls-remote origin main` с локальным HEAD. Локальный коммит не опубликован.

## 4. Не перекладывать работу на владельца

Не просить повторно сообщать токены, искать документацию, проверять GitHub вручную,
повторять команды разработчика или ставить инструменты, если возможна сборка в CI.

## 5. QA и релиз

- QA — только отдельная независимая сессия, из песочницы только облачная:
  `python3 scripts/qa_cloud.py --prompt-file <промпт> --out docs/qa/<этап>-qa-N.md`.
  Отчёт приходит внутри `finish`; локальный Agent Server (`127.0.0.1:60000`) отвечает 401.
- Разработчик не пишет `docs/qa/*` и не проводит приёмочный QA.
- Сборка APK — только локально: `scripts/local_apk.sh` (нужен постоянный ключ в
  окружении). GitHub Actions APK не собирает (docs/CONTEXT.md §0.26).
- Релиз только после READY: `python3 scripts/release_guard.py --tag vX.Y.Z --sha <sha>`,
  затем `gh release create vX.Y.Z` с `~/build/dist/neurogruzchik-arm64-v8a.apk` и
  `SHA256SUMS.txt` (`GH_TOKEN=$OpenHandsCloudFreeDeepSeek`); после — проверить ассеты
  и SHA256.

## 6. Итоговый отчёт

Прочитанные документы; что проверено в окружении; чем подтверждён доступ на запись;
созданные коммиты и ссылки; совпадение локального и удалённого SHA; тесты и CI;
результат независимого QA; незавершённое и подтверждённые блокеры. Промежуточный
результат за окончательный не выдавать.

## Инварианты репозитория

- `scripts/check_android_deps.py` в CI: `neurocore`, `image`, `geo-types`, `imageproc` обязаны быть
  в общих `[dependencies]`, иначе Android-сборка не видит их (случай `ce56ad5`).
- `.githooks/pre-push` выполняется после авторизации, поэтому 403 сам не ловит;
  основная защита — helper, который без секрета падает с объяснением.
- `GIT_TERMINAL_PROMPT=0`: отсутствие учётных данных падает сразу, без запроса пароля.
- Память чата: `.agent_tmp/CHAT_MEMORY.md`, перечитывать после паузы.
