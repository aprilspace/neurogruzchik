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
    json: Vec<String>,
}

pub struct Storage {
    conn: Connection,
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
        self.conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;")?;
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

    pub fn set_meta(&self, key: &str, value: &str) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT INTO meta(key, value) VALUES(?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    fn load_all<T: serde::de::DeserializeOwned>(&self, table: &str) -> Vec<T> {
        let sql = format!("SELECT data FROM {} ORDER BY id", table);
        let mut stmt = match self.conn.prepare(&sql) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        let rows = stmt.query_map([], |r| r.get::<_, String>(0));
        let mut out = Vec::new();
        if let Ok(iter) = rows {
            for r in iter.flatten() {
                if let Ok(v) = serde_json::from_str::<T>(&r) {
                    out.push(v);
                }
            }
        }
        out
    }

    /// Пишет таблицу внутри уже открытой транзакции: изменённые строки — UPDATE по rowid,
    /// при смене состава (добавили/удалили) — полная перезапись таблицы.
    fn write_table<T: serde::ser::Serialize + RowKey>(
        tx: &rusqlite::Transaction<'_>,
        table: &str,
        items: &[T],
        cache: &mut TableCache,
    ) -> rusqlite::Result<()> {
        let ids: Vec<String> = items.iter().map(|it| it.key().to_string()).collect();
        let json: Vec<String> = items
            .iter()
            .map(|it| serde_json::to_string(it).unwrap_or_default())
            .collect();
        // Хвост дописался (история, новые ролики) — старые строки не трогаем.
        let appended = ids.len() >= cache.ids.len() && ids[..cache.ids.len()] == cache.ids[..];
        if !appended && (ids != cache.ids || cache.rowids.len() != ids.len()) {
            tx.execute(&format!("DELETE FROM {}", table), [])?;
            let mut stmt = tx.prepare(&format!("INSERT INTO {}(data) VALUES(?1)", table))?;
            let mut rowids = Vec::with_capacity(json.len());
            for data in &json {
                stmt.execute(params![data])?;
                rowids.push(tx.last_insert_rowid());
            }
            drop(stmt);
            *cache = TableCache { rowids, ids, json };
            return Ok(());
        }
        if !cache.json.is_empty() {
            let mut stmt = tx.prepare(&format!("UPDATE {} SET data = ?1 WHERE rowid = ?2", table))?;
            for i in 0..cache.json.len() {
                if cache.json[i] != json[i] {
                    stmt.execute(params![json[i], cache.rowids[i]])?;
                    cache.json[i] = json[i].clone();
                }
            }
        }
        if json.len() > cache.json.len() {
            let mut stmt = tx.prepare(&format!("INSERT INTO {}(data) VALUES(?1)", table))?;
            for i in cache.json.len()..json.len() {
                stmt.execute(params![json[i]])?;
                cache.rowids.push(tx.last_insert_rowid());
                cache.json.push(json[i].clone());
            }
        }
        cache.ids = ids;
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
        let mut rolls: Vec<Roll> = self.load_all("rolls");
        let tasks: Vec<Task> = self.load_all("tasks");
        let history: Vec<HistoryEntry> = self.load_all("history");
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
        Self::write_table(&tx, "rolls", &b.rolls, &mut self.rolls_cache)?;
        Self::write_table(&tx, "tasks", &b.tasks, &mut self.tasks_cache)?;
        Self::write_table(&tx, "history", &b.history, &mut self.history_cache)?;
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
    use crate::model::*;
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
        let roll_json: usize = b.rolls.iter().map(|r| serde_json::to_string(r).unwrap().len()).sum();
        let hist_json: usize = b.history.iter().map(|h| serde_json::to_string(h).unwrap().len()).sum();
        eprintln!(
            "save_board 5000 роликов + 5000 истории: {best:.1} мс; JSON роликов {} КБ, истории {} КБ, территория {} КБ; файл БД {} КБ",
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
        let _ = std::fs::remove_dir_all(&dir);
    }
}
