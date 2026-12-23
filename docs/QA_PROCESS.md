# Процесс параллельной разработки и независимого QA

Правило действует для каждой существенной задачи, меняющей код/функциональность,
и обязательно перед релизом. Developer и QA работают параллельно.

## Роли

- **Developer** — основная рабочая папка `neurogruzchik/`, ветка `main`. Делает коммиты
  логическими этапами, пушит в `main`, не ждёт завершения QA по предыдущему этапу.
- **QA** — отдельный разговор OpenHands Agent Canvas, работающий **только в отдельном
  Git worktree** на **точном SHA** проверяемого коммита. QA не меняет исходники,
  не коммитит, не пушит, не запускает workflow/release и не трогает основную папку.

## Как запустить QA

1. Developer коммитит этап и получает SHA: `git rev-parse HEAD`.
2. Подготовить самодостаточный промпт (файл вне репозитория или в `.agent_tmp/`):
   репозиторий, точный SHA (QA обязан проверить `git rev-parse HEAD`), критерии
   приёмки, что проверить, запреты и формат отчёта (READY / NOT READY, «Подтверждено»,
   Critical/Major/Minor/Nit с доказательствами, непроверенное).
3. Запустить изолированный QA-разговор:

   ```powershell
   python scripts/qa_launch.py --sha <full-sha> --title "QA: <этап>" --prompt-file <файл-промпта>
   ```

   Скрипт сам находит Agent Server и ключ, берёт зашифрованные настройки
   (`GET /api/settings`, `X-Expose-Secrets: encrypted`), создаёт разговор с
   `worktree=true`, `worktree_options={base:"ref", ref:<sha>, branch_prefix:"qa-"}`,
   рабочей папкой репозитория и инструментами `terminal`, `file_editor`,
   `task_tracker`. Секреты не печатаются и не хранятся в скрипте.
   Результат — `id` разговора, путь worktree и ссылка на UI.

### Разные окружения (запуск переносим)

Скрипт работает и на машине владельца (Agent Canvas), и в сандбоксе, поэтому
ничего не захардкожено:

- **Agent Server** — `--base-url`, иначе `OPENHANDS_API_URL`, иначе автопоиск
  `localhost:18000` → `127.0.0.1:60000` → `localhost:8001` (побеждает первый,
  кто ответил на `/api/settings`).
- **Ключ сессии** — `--api-key-env <имя>`, иначе первый найденный из
  `OPENHANDS_AUTOMATION_API_KEY`, `SESSION_API_KEY`, `OH_SESSION_API_KEYS_0`,
  `LOCAL_BACKEND_API_KEY`, иначе `~/.openhands/agent-canvas/api-key.txt`.
- **LLM для QA** — обычно берётся из `/api/settings`. Если там ключа нет (часть
  сандбоксов выдаёт его только самому разговору), скрипт наследует блок `llm`
  из состояния последнего рабочего разговора Agent Server
  (`OH_CONVERSATIONS_PATH`, `OH_PERSISTENCE_DIR/conversations` или
  `~/.openhands/conversations`). Явно: `--llm-from-conversation <id>`,
  `--conversations-dir <path>`; отключить: `--no-inherit-llm`.
  Ключ остаётся на машине и передаётся только локальному серверу.
- **Проверка запуска** — `--verify-seconds` (по умолчанию 45): скрипт смотрит
  события нового разговора и завершается с кодом 3, если тот упал сразу
  (например `LLMAuthenticationError`), вместо тихого создания мёртвого QA.
  `0` — не проверять.

Полезно после запуска: `server`, `key_source`, `llm_from`, `api_url`
и `startup_error` в выводе скрипта показывают, куда именно он подключился.
Путь worktree печатается в `workspace.working_dir` — он разный в разных
окружениях (`C:\tmp\conversation-worktrees\...` на Windows,
`/tmp/conversation-worktrees/...` в сандбоксе).

### Важно: fallback `launch_child_conversation`

Инструмент `launch_child_conversation(target="local", isolation="worktree")` режет
worktree только от Git-репозитория в корне **текущей рабочей папки разговора**.
Корень этой рабочей папки (`...\4f6210ec9c354113ab1442e1309f5ab7`) — не Git-репозиторий
(репозиторий лежит в подпапке `neurogruzchik/`), поэтому инструмент откатывается к
`isolation="shared"` и запускает QA в общей папке Developer. Такой запуск **не является
изолированным**: QA обязан вернуть NOT READY с блокером процесса, не проверяя код,
а Developer должен запустить QA через `scripts/qa_launch.py` (API с `worktree=true`).
Никогда не принимать `isolation="shared"` для QA.

## Проверка изоляции и SHA

Перед проверкой QA (и Developer при аудите) фиксирует:

```powershell
git rev-parse HEAD                      # должен совпасть с переданным SHA
git status -sb                          # ветка qa-<id>, чистое дерево
git rev-parse --show-toplevel           # путь worktree, НЕ основная папка
git rev-parse --git-dir                 # .../neurogruzchik/.git/worktrees/...
git worktree list                       # отдельная строка для QA-worktree
```

## Цикл исправлений

1. QA возвращает отчёт. Developer сохраняет его в `docs/qa/` (QA сам исходники не меняет).
2. Developer исправляет все **Critical** и **Major** в основной папке, коммитит, пушит.
3. Developer запускает повторную проверку на новом SHA (указать раунд и что проверяется).
4. Этап принят после READY (нет Critical/Major). Ожидание QA не блокирует разработку
   следующего этапа; перед релизом обязательна финальная проверка релизного коммита.

## После завершения QA

Worktree QA остаётся в `C:\tmp\conversation-worktrees\<qa-conversation-id>\neurogruzchik`
и не мешает основной работе. Удалять его можно только когда отчёт получен и сохранён:
`git worktree remove <путь>` (из основной папки `neurogruzchik/`).
