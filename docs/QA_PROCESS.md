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

   Скрипт берёт зашифрованные настройки из локального Agent Server
   (`GET /api/settings`, `X-Expose-Secrets: encrypted`), создаёт разговор с
   `worktree=true`, `worktree_options={base:"ref", ref:<sha>, branch_prefix:"qa-"}`,
   рабочей папкой `neurogruzchik/` и инструментами `terminal`, `file_editor`,
   `task_tracker`. Секреты не печатаются и не хранятся в скрипте.
   Результат — `id` разговора, путь worktree и ссылка на UI.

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
