//! Локальное хранилище на SQLite (rusqlite, bundled — без системной libsqlite3).

use crate::board::Board;
use crate::model::*;
use rusqlite::{params, Connection};
use std::path::Path;

/// Что уже лежит в таблице: порядок строк, их бизнес-ключи и JSON. Нужно, чтобы
/// на каждое действие писать только изменённые строки, а не всю базу заново.
#[derive(Default)]
struct TableCache {
    rowids: Vec<i64>,
    ids: Vec<String>,

    /// Хеш содержимого строки: сравнение без сериализации. Пустой `json` — строка
    /// ещё не сериализована в этом кеше.
    hashes: Vec<u64>,
    json: Vec<String>,
}

/// Есть ли в таблице строки (запрос по первичному ключу, без чтения данных).
fn table_has_rows(tx: &rusqlite::Transaction<'_>, table: &str) -> rusqlite::Result<bool> {
    let n: i64 = tx.query_row(&format!("SELECT COUNT(*) FROM (SELECT 1 FROM {} LIMIT 1)", table), [], |r| r.get(0))?;
    Ok(n > 0)
}

/// Хеши содержимого строк. `state` — один и тот же на всё время жизни хранилища:
/// у `RandomState` случайный ключ на каждый экземпляр, и новый ключ на каждое
/// сохранение делал бы «изменёнными» все строки сразу.
fn content_hashes<T: std::hash::Hash>(
    items: &[T],
    state: &std::collections::hash_map::RandomState,
) -> Vec<u64> {
    use std::hash::{BuildHasher, Hasher};
    items
        .iter()
        .map(|it| {
            let mut h = state.build_hasher();
            it.hash(&mut h);
            h.finish()
        })
        .collect()
}

pub struct Storage {
    conn: Connection,
    hash_state: std::collections::hash_map::RandomState,
    /// Сколько строк реально записано с момента открытия: защита от регрессий,
    /// когда «неизменённое» снова начинает писаться целиком.
    rows_written: u64,
    rolls_cache: TableCache,
    tasks_cache: TableCache,
    history_cache: TableCache,
    /// true, если при загрузке схема была приведена к новой стандартной версии.
    pub schema_migrated: bool,
    /// Схема заменена целиком (а не только входы подтянуты).
    pub schema_replaced: bool,
}

/// Строка таблицы знает свой бизнес-ключ: без второго разбора JSON на каждую строку.
pub trait RowKey {
    fn key(&self) -> &str;
}

impl RowKey for Roll {
    fn key(&self) -> &str {
        &self.id
    }
}

impl RowKey for Task {
    fn key(&self) -> &str {
        &self.id
    }
}

impl RowKey for HistoryEntry {
    fn key(&self) -> &str {
        &self.id
    }
}

impl Storage {
    pub fn open<P: AsRef<Path>>(path: P) -> rusqlite::Result<Storage> {
        let conn = Connection::open(path)?;
        let s = Storage {
            conn,
            hash_state: std::collections::hash_map::RandomState::new(),
            rows_written: 0,
            rolls_cache: TableCache::default(),
            tasks_cache: TableCache::default(),
            history_cache: TableCache::default(),
            schema_migrated: false,
            schema_replaced: false,
        };
        s.init()?;
        Ok(s)
    }

    pub fn open_in_memory() -> rusqlite::Result<Storage> {
        let conn = Connection::open_in_memory()?;
        let s = Storage {
            conn,
            hash_state: std::collections::hash_map::RandomState::new(),
            rows_written: 0,
            rolls_cache: TableCache::default(),
            tasks_cache: TableCache::default(),
            history_cache: TableCache::default(),
            schema_migrated: false,
            schema_replaced: false,
        };
        s.init()?;
        Ok(s)
    }

    fn init(&self) -> rusqlite::Result<()> {
        // WAL и NORMAL: одна синхронизация на транзакцию вместо трёх, запись не
        // блокирует чтение. Потеря при падении процесса — максимум последняя транзакция,
        // при выключении питания — файл остаётся целым.
        // WAL + NORMAL — одна синхронизация на транзакцию; кэш страниц 8 МБ и mmap
        // убирают повторные чтения с флеш-памяти (этап A, A9).
        self.conn.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;
             PRAGMA cache_size=-8000; PRAGMA mmap_size=67108864;
             PRAGMA temp_store=MEMORY;",
        )?;
        self.conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS rolls (id INTEGER PRIMARY KEY AUTOINCREMENT, data TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS tasks (id INTEGER PRIMARY KEY AUTOINCREMENT, data TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS history (id INTEGER PRIMARY KEY AUTOINCREMENT, data TEXT NOT NULL);",
        )?;
        Ok(())
    }

    pub fn get_meta(&self, key: &str) -> Option<String> {
        self.conn
            .query_row("SELECT value FROM meta WHERE key = ?1", params![key], |r| r.get(0))
            .ok()
    }

    /// Сколько строк таблиц записано с момента открытия (для тестов и замеров).
    pub fn rows_written(&self) -> u64 {
        self.rows_written
    }

    pub fn set_meta(&self, key: &str, value: &str) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT INTO meta(key, value) VALUES(?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    /// Читает таблицу и заодно отдаёт rowid каждой строки: по ним кеш
    /// (`TableCache`) восстанавливается сразу после открытия БД.
    fn load_all<T: serde::de::DeserializeOwned>(&self, table: &str) -> (Vec<i64>, Vec<T>) {
        let sql = format!("SELECT rowid, data FROM {} ORDER BY id", table);
        let mut stmt = match self.conn.prepare(&sql) {
            Ok(s) => s,
            Err(_) => return (Vec::new(), Vec::new()),
        };
        let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)));
        let mut rowids = Vec::new();
        let mut out = Vec::new();
        if let Ok(iter) = rows {
            for r in iter.flatten() {
                if let Ok(v) = serde_json::from_str::<T>(&r.1) {
                    rowids.push(r.0);
                    out.push(v);
                }
            }
        }
        (rowids, out)
    }

    /// Восстанавливает кеш таблицы по загруженным строкам. Без этого после
    /// переоткрытия БД кеш пуст, «дописать хвост» срабатывает вакуумно и таблица
    /// дублируется на первом же сохранении (QA раунд 2, Critical №1).
    fn cache_of<T: serde::ser::Serialize + RowKey + std::hash::Hash>(
        rowids: Vec<i64>,
        items: &[T],
        hash_state: &std::collections::hash_map::RandomState,
    ) -> TableCache {
        TableCache {
            rowids,
            ids: items.iter().map(|it| it.key().to_string()).collect(),
            hashes: content_hashes(items, hash_state),
            json: items
                .iter()
                .map(|it| serde_json::to_string(it).unwrap_or_default())
                .collect(),
        }
    }

    /// Пишет таблицу внутри уже открытой транзакции: изменённые строки — UPDATE по rowid,
    /// при смене состава (добавили/удалили) — полная перезапись таблицы.
    fn write_table<T: serde::ser::Serialize + RowKey + std::hash::Hash>(
        tx: &rusqlite::Transaction<'_>,
        table: &str,
        items: &[T],
        cache: &mut TableCache,
        hash_state: &std::collections::hash_map::RandomState,
        rows_written: &mut u64,
    ) -> rusqlite::Result<()> {
        let ids: Vec<&str> = items.iter().map(|it| it.key()).collect();
        let hashes = content_hashes(items, hash_state);
        // Хвост дописался (история, новые ролики) — старые строки не трогаем.
        // Пустой кеш при непустой таблице — не «всё дописано», а потерянное состояние
        // кеша: тогда только полная перезапись, иначе строки задвоятся.
        let cache_lost = cache.ids.is_empty() && table_has_rows(tx, table)?;
        let same_prefix = ids.len() >= cache.ids.len()
            && cache.ids.iter().zip(&ids).all(|(a, b)| a == *b);
        let appended = same_prefix && !cache_lost;
        if !appended && (cache.ids.len() != ids.len() || !same_prefix || cache.rowids.len() != ids.len()) {
            tx.execute(&format!("DELETE FROM {}", table), [])?;
            let mut stmt = tx.prepare(&format!("INSERT INTO {}(data) VALUES(?1)", table))?;
            let mut rowids = Vec::with_capacity(ids.len());
            let mut json = Vec::with_capacity(ids.len());
            for it in items {
                let data = serde_json::to_string(it).unwrap_or_default();
                stmt.execute(params![data])?;
                rowids.push(tx.last_insert_rowid());
                json.push(data);
                *rows_written += 1;
            }
            drop(stmt);
            *cache = TableCache {
                rowids,
                ids: ids.iter().map(|s| (*s).to_string()).collect(),
                hashes,
                json,
            };
            return Ok(());
        }
        // Изменённые строки находим по хешу содержимого: сериализуем только их.
        let known = cache.hashes.len().min(hashes.len());
        for i in 0..known {
            if cache.hashes[i] != hashes[i] {
                let data = serde_json::to_string(&items[i]).unwrap_or_default();
                tx.execute(
                    &format!("UPDATE {} SET data = ?1 WHERE rowid = ?2", table),
                    params![data, cache.rowids[i]],
                )?;
                if i < cache.json.len() {
                    cache.json[i] = data;
                }
                *rows_written += 1;
            }
        }
        if hashes.len() > cache.hashes.len() {
            let mut stmt = tx.prepare(&format!("INSERT INTO {}(data) VALUES(?1)", table))?;
            for i in cache.hashes.len()..hashes.len() {
                let data = serde_json::to_string(&items[i]).unwrap_or_default();
                stmt.execute(params![data])?;
                cache.rowids.push(tx.last_insert_rowid());
                cache.json.push(data);
                *rows_written += 1;
            }
        }
        if cache.ids.len() != ids.len() || cache.ids.iter().zip(&ids).any(|(a, b)| a != b) {
            cache.ids = ids.iter().map(|s| (*s).to_string()).collect();
        }
        cache.hashes = hashes;
        Ok(())
    }

    /// Загружает всё состояние. При первом запуске создаёт примерную схему и демо-данные.
    pub fn load_board(&mut self) -> Board {
        let mut territory: Territory = match self.get_meta("territory") {
            Some(s) => serde_json::from_str(&s).unwrap_or_else(|_| crate::territory::seed_territory()),
            None => {
                let t = crate::territory::seed_territory();
                let _ = self.set_meta("territory", &serde_json::to_string(&t).unwrap_or_default());
                t
            }
        };
        let migrated = crate::territory::migrate_legacy_names(&mut territory);
        // Миграция стандартной схемы: ряд контейнеров 1–4 вплотную, 5–8 над ними.
        // Если пользователь ничего своего не вводил (старая стандартная схема) —
        // заменяем целиком; иначе оставляем геометрию и только подтягиваем входы.
        let mut schema_changed = false;
        let mut schema_replaced = false;
        if territory.schema_version < crate::territory::SCHEMA_VERSION {
            if territory.is_legacy_default() {
                territory = crate::territory::seed_territory();
                schema_changed = true;
                schema_replaced = true;
            } else {
                territory.schema_version = crate::territory::SCHEMA_VERSION;
                territory.sync_all_entrances();
                schema_changed = true;
            }
        }
        let (roll_rowids, mut rolls): (Vec<i64>, Vec<Roll>) = self.load_all("rolls");
        let (task_rowids, tasks): (Vec<i64>, Vec<Task>) = self.load_all("tasks");
        let (history_rowids, history): (Vec<i64>, Vec<HistoryEntry>) = self.load_all("history");
        self.rolls_cache = Self::cache_of(roll_rowids, &rolls, &self.hash_state);
        self.tasks_cache = Self::cache_of(task_rowids, &tasks, &self.hash_state);
        self.history_cache = Self::cache_of(history_rowids, &history, &self.hash_state);
        let next_roll = self
            .get_meta("next_roll")
            .and_then(|s| s.parse().ok())
            .unwrap_or(1);
        let next_task = self
            .get_meta("next_task")
            .and_then(|s| s.parse().ok())
            .unwrap_or(1);
        let next_history = self
            .get_meta("next_history")
            .and_then(|s| s.parse().ok())
            .unwrap_or(1);
        let seeded = self.get_meta("seeded").is_some();
        let mut board = Board {
            next_roll,
            next_task,
            next_history,
            rolls: std::mem::take(&mut rolls),
            tasks,
            history,
            territory,
        };
        if !seeded {
            let at = crate::now_ts();
            let demo = crate::board::demo_rolls(at);
            board.rolls = demo;
            board.next_roll = board.rolls.len() as u32 + 1;
            let _ = self.set_meta("seeded", "1");
            let _ = self.save_board(&board);
        } else if migrated {
            let _ = self.save_board(&board);
        }
        if schema_changed {
            self.schema_migrated = true;
            self.schema_replaced = schema_replaced;
            let _ = self.save_board(&board);
        }
        board
    }

    pub fn save_board(&mut self, b: &Board) -> rusqlite::Result<()> {
        let territory = serde_json::to_string(&b.territory).unwrap_or_default();
        let meta = [
            ("next_roll", b.next_roll.to_string()),
            ("next_task", b.next_task.to_string()),
            ("next_history", b.next_history.to_string()),
            ("territory", territory),
        ];
        let tx = self.conn.transaction()?;
        let mut written = 0;
        Self::write_table(&tx, "rolls", &b.rolls, &mut self.rolls_cache, &self.hash_state, &mut written)?;
        Self::write_table(&tx, "tasks", &b.tasks, &mut self.tasks_cache, &self.hash_state, &mut written)?;
        Self::write_table(&tx, "history", &b.history, &mut self.history_cache, &self.hash_state, &mut written)?;
        self.rows_written += written;
        // Мета-ключей четыре штуки (десятки байт), их пишем всегда: условная запись
        // экономит доли микросекунды, но требует согласовывать кеш с прямыми set_meta.
        let mut stmt = tx.prepare(
            "INSERT INTO meta(key, value) VALUES(?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )?;
        for (key, value) in meta {
            stmt.execute(params![key, value])?;
        }
        drop(stmt);
        tx.commit()
    }

    /// Полный сброс базы (используется при импорте резервной копии).
    pub fn reset(&mut self) -> rusqlite::Result<()> {
        self.conn.execute_batch("DELETE FROM rolls; DELETE FROM tasks; DELETE FROM history; DELETE FROM meta;")?;
        self.rolls_cache = TableCache::default();
        self.tasks_cache = TableCache::default();
        self.history_cache = TableCache::default();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::territory::{seed_territory, SCHEMA_VERSION};
    use crate::model::Settings;

    fn legacy_territory() -> crate::model::Territory {
        let mut t = seed_territory();
        t.schema_version = 1;
        for c in t.containers.iter_mut() {
            c.w = 36.0;
            c.h = 20.0;
        }
        // Расстояния старой схемы v0.5.0.
        let legacy = [
            ("e1", 45.0), ("e2", 20.0), ("e3", 20.0), ("e4", 40.0), ("e5", 40.0),
            ("e6", 40.0), ("e7", 45.0), ("e8", 25.0), ("e9", 22.0), ("e10", 25.0),
            ("e11", 6.0), ("e12", 20.0), ("e13", 20.0), ("e14", 40.0), ("e15", 40.0),
            ("e16", 40.0), ("e17", 40.0), ("e19", 110.0), ("e20", 95.0), ("e21", 60.0),
        ];
        t.edges.retain(|e| legacy.iter().any(|(id, _)| *id == e.id));
        for e in t.edges.iter_mut() {
            e.distance_m = legacy.iter().find(|(id, _)| *id == e.id).unwrap().1;
            e.closed = false;
        }
        t
    }

    fn store(storage: &mut Storage, t: &crate::model::Territory) {
        storage
            .set_meta("territory", &serde_json::to_string(t).unwrap())
            .unwrap();
    }

    fn sample_board() -> Board {
        let mut b = Board {
            rolls: Vec::new(),
            tasks: Vec::new(),
            history: Vec::new(),
            territory: seed_territory(),
            next_roll: 4,
            next_task: 1,
            next_history: 1,
        };
        for i in 0..3 {
            b.rolls.push(Roll {
                id: format!("R{i}"),
                name: format!("Ролик {i}"),
                color: String::new(),
                batch: String::new(),
                length_m: 10.0 * i as f64,
                weight_kg: 0.0,
                location: Location {
                    container: "К01".into(),
                    storage: StorageKind::Rack,
                    section: 1,
                    level: 1,
                    note: String::new(),
                },
                notes: String::new(),
                status: RollStatus::AtPlace,
                created_at: 0,
                updated_at: 0,
            });
        }
        b
    }

    /// Инкрементальная запись: правка, добавление, удаление и повторное открытие базы
    /// дают ровно то состояние, что в памяти.
    #[test]
    fn incremental_save_matches_memory() {
        let dir = std::env::temp_dir().join(format!("ng-inc-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("inc.db");
        let _ = std::fs::remove_file(&path);
        let mut b = sample_board();
        {
            let mut st = Storage::open(&path).unwrap();
            st.set_meta("seeded", "1").unwrap();
            st.save_board(&b).unwrap();
            b.rolls[1].name = "Переименован".into();
            st.save_board(&b).unwrap();
            b.rolls.push(Roll { id: "R9".into(), ..b.rolls[0].clone() });
            st.save_board(&b).unwrap();
            b.rolls.remove(0);
            st.save_board(&b).unwrap();
            b.territory.settings.walk_speed_m_per_min = 77.0;
            st.save_board(&b).unwrap();
            // Прямая запись мета не должна «залипнуть» в кеше.
            st.set_meta("next_task", "42").unwrap();
            b.next_task = 7;
            st.save_board(&b).unwrap();
        }
        let mut st2 = Storage::open(&path).unwrap();
        let loaded = st2.load_board();
        assert_eq!(loaded.rolls.len(), 3, "состав роликов после удаления");
        assert_eq!(loaded.rolls[0].id, "R1");
        assert_eq!(loaded.rolls[0].name, "Переименован");
        assert_eq!(loaded.rolls[2].id, "R9");
        assert_eq!(loaded.next_task, 7, "прямая запись мета перекрыта сохранением");
        assert!((loaded.territory.settings.walk_speed_m_per_min - 77.0).abs() < 1e-9);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Повторное сохранение того же состояния не пишет ни одной строки таблиц.
    /// Тест ловит регрессию, когда сравнение «изменилось ли» ломается и база
    /// переписывается целиком на каждое действие.
    #[test]
    fn unchanged_board_writes_no_rows() {
        let dir = std::env::temp_dir().join(format!("ng-noop-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("noop.db");
        let _ = std::fs::remove_file(&path);
        let b = sample_board();
        let mut st = Storage::open(&path).unwrap();
        st.set_meta("seeded", "1").unwrap();
        st.save_board(&b).unwrap();
        let after_first = st.rows_written();
        st.save_board(&b).unwrap();
        st.save_board(&b).unwrap();
        assert_eq!(st.rows_written(), after_first, "неизменённая база переписана");
        let mut b2 = b.clone();
        b2.rolls[0].notes = "правка".into();
        st.save_board(&b2).unwrap();
        assert_eq!(st.rows_written(), after_first + 1, "должна записаться ровно одна строка");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Приложение всегда работает так: `open` → `load_board` → действие → `save_board`.
    /// Повторное открытие не должно ни дублировать строки, ни переписывать их.
    #[test]
    fn reopen_then_save_does_not_duplicate_rows() {
        let dir = std::env::temp_dir().join(format!("ng-reopen-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("reopen.db");
        let _ = std::fs::remove_file(&path);

        let mut b = sample_board();
        {
            let mut st = Storage::open(&path).unwrap();
            st.set_meta("seeded", "1").unwrap();
            st.save_board(&b).unwrap();
            assert_eq!(st.rows_written(), 3, "первое сохранение пишет ровно 3 ролика");
        }
        let count = |p: &std::path::Path| -> i64 {
            let c = rusqlite::Connection::open(p).unwrap();
            c.query_row("SELECT COUNT(*) FROM rolls", [], |r| r.get(0)).unwrap()
        };
        assert_eq!(count(&path), 3, "в базе три ролика");

        for pass in 1..=3 {
            let mut st = Storage::open(&path).unwrap();
            let loaded = st.load_board();
            assert_eq!(loaded.rolls.len(), 3, "проход {pass}: загружено 3 ролика");
            b = loaded;
            b.rolls[1].name = format!("Переименован {pass}");
            let before = st.rows_written();
            st.save_board(&b).unwrap();
            assert_eq!(st.rows_written(), before + 1, "проход {pass}: записана одна строка");
            assert_eq!(count(&path), 3, "проход {pass}: строки задублировались");
        }
        let mut st = Storage::open(&path).unwrap();
        let loaded = st.load_board();
        assert_eq!(loaded.rolls[1].name, "Переименован 3");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Пустой кеш при непустой таблице не должен приводить к дописыванию поверх.
    #[test]
    fn lost_cache_does_not_duplicate_rows() {
        let dir = std::env::temp_dir().join(format!("ng-lost-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("lost.db");
        let _ = std::fs::remove_file(&path);
        let b = sample_board();
        {
            let mut st = Storage::open(&path).unwrap();
            st.set_meta("seeded", "1").unwrap();
            st.save_board(&b).unwrap();
        }
        // Имитация потерянного кеша: сохраняем из свежего Storage без load_board.
        {
            let mut st = Storage::open(&path).unwrap();
            st.save_board(&b).unwrap();
        }
        let c = rusqlite::Connection::open(&path).unwrap();
        let n: i64 = c.query_row("SELECT COUNT(*) FROM rolls", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 3, "строки задвоились при пустом кеше");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn untouched_legacy_schema_is_replaced() {
        let mut st = Storage::open_in_memory().unwrap();
        store(&mut st, &legacy_territory());
        let board = st.load_board();
        assert!(st.schema_migrated);
        assert!(st.schema_replaced);
        assert_eq!(board.territory.schema_version, SCHEMA_VERSION);
        assert_eq!(board.territory.container("К01").unwrap().w, 20.0);
    }

    #[test]
    fn user_changes_survive_migration() {
        let mut st = Storage::open_in_memory().unwrap();
        let mut t = legacy_territory();
        // Пользователь ввёл свои расстояния и закрыл проход.
        if let Some(e) = t.edges.iter_mut().find(|e| e.id == "e1") {
            e.distance_m = 33.0;
        }
        if let Some(e) = t.edges.iter_mut().find(|e| e.id == "e2") {
            e.closed = true;
        }
        t.settings = Settings { walk_speed_m_per_min: 55.0, ..Settings::default() };
        store(&mut st, &t);

        let board = st.load_board();
        assert!(st.schema_migrated);
        assert!(!st.schema_replaced, "пользовательскую схему целиком не заменяем");
        let e1 = board.territory.edges.iter().find(|e| e.id == "e1").unwrap();
        assert!((e1.distance_m - 33.0).abs() < 1e-9, "расстояние потеряно");
        let e2 = board.territory.edges.iter().find(|e| e.id == "e2").unwrap();
        assert!(e2.closed, "закрытый проход потерян");
        assert!((board.territory.settings.walk_speed_m_per_min - 55.0).abs() < 1e-9);
        assert_eq!(board.territory.schema_version, SCHEMA_VERSION);
    }
}

#[cfg(test)]
mod bench_persist {
    use super::*;
    use crate::territory::seed_territory;
    use std::time::Instant;

    fn big_board(rolls: usize, hist: usize) -> Board {
        let mut b = Board {
            rolls: Vec::new(),
            tasks: Vec::new(),
            history: Vec::new(),
            territory: seed_territory(),
            next_roll: 1,
            next_task: 1,
            next_history: 1,
        };
        for i in 0..rolls {
            b.rolls.push(Roll {
                id: format!("R{i:05}"),
                name: format!("Ткань {i}"),
                color: "беж".into(),
                batch: format!("П{}", i % 40),
                length_m: 50.0,
                weight_kg: 0.0,
                location: Location {
                    container: "К01".into(),
                    storage: StorageKind::Rack,
                    section: 3,
                    level: 1,
                    note: String::new(),
                },
                notes: String::new(),
                status: RollStatus::AtPlace,
                created_at: 1_700_000_000,
                updated_at: 1_700_000_000,
            });
        }
        for i in 0..hist {
            b.history.push(HistoryEntry {
                id: format!("H{i:05}"),
                roll_id: format!("R{:05}", i % rolls.max(1)),
                roll_label: format!("Ткань {i}"),
                at: 1_700_000_000 + i as i64,
                from: None,
                to: None,
                action: "take".into(),
                comment: String::new(),
            });
        }
        b
    }

    #[test]
    fn bench_save_board() {
        let dir = std::env::temp_dir().join(format!("ng-bench-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("bench.db");
        let _ = std::fs::remove_file(&path);
        let mut st = Storage::open(&path).unwrap();
        let b = big_board(5000, 5000);
        let terr = serde_json::to_string(&b.territory).unwrap();
        let mut best = f64::MAX;
        for _ in 0..3 {
            let t0 = Instant::now();
            st.save_board(&b).unwrap();
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            best = best.min(ms);
        }
        // Полная запись с нуля: пустая база и пустой кеш — 10 000 строк за один вызов.
        let fresh_path = dir.join("fresh.db");
        let _ = std::fs::remove_file(&fresh_path);
        let mut fresh = Storage::open(&fresh_path).unwrap();
        fresh.set_meta("seeded", "1").unwrap();
        let t0 = Instant::now();
        fresh.save_board(&b).unwrap();
        let full_ms = t0.elapsed().as_secs_f64() * 1000.0;
        eprintln!(
            "полная запись с нуля (10 000 строк): {full_ms:.1} мс, записано строк {}",
            fresh.rows_written()
        );
        let roll_json: usize = b.rolls.iter().map(|r| serde_json::to_string(r).unwrap().len()).sum();
        let hist_json: usize = b.history.iter().map(|h| serde_json::to_string(h).unwrap().len()).sum();
        eprintln!(
            "save_board без изменений (5000+5000 уже в базе): {best:.1} мс; JSON роликов {} КБ, истории {} КБ, территория {} КБ; файл БД {} КБ",
            roll_json / 1024,
            hist_json / 1024,
            terr.len() / 1024,
            std::fs::metadata(&path).map(|m| m.len() / 1024).unwrap_or(0)
        );
        // Типичное действие: изменился один ролик и дописалась одна запись истории.
        let mut b2 = b.clone();
        let mut best_action = f64::MAX;
        for k in 0..3 {
            b2.rolls[2500].updated_at += 1 + k;
            b2.history.push(HistoryEntry {
                id: format!("HX{k}"),
                roll_id: "R02500".into(),
                roll_label: "Ткань 2500".into(),
                at: 1_700_000_000 + k as i64,
                from: None,
                to: None,
                action: "take".into(),
                comment: String::new(),
            });
            let t0 = Instant::now();
            st.save_board(&b2).unwrap();
            best_action = best_action.min(t0.elapsed().as_secs_f64() * 1000.0);
        }
        eprintln!("save_board типичное действие (1 ролик + 1 история): {best_action:.2} мс");
        // Где именно время: только хеши строк и только сериализация.
        let t0 = Instant::now();
        let h = content_hashes(&b2.rolls, &std::collections::hash_map::RandomState::new());
        let t_hash = t0.elapsed().as_secs_f64() * 1000.0;
        let t0 = Instant::now();
        let j: usize = b2.rolls.iter().map(|r| serde_json::to_string(r).unwrap().len()).sum();
        let t_ser = t0.elapsed().as_secs_f64() * 1000.0;
        eprintln!("хеши 5000 роликов {t_hash:.2} мс ({} шт), сериализация 5000 роликов {t_ser:.2} мс ({j} Б)", h.len());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
