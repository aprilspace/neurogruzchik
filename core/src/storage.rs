//! Локальное хранилище на SQLite (rusqlite, bundled — без системной libsqlite3).

use crate::board::Board;
use crate::model::*;
use rusqlite::{params, Connection};
use std::path::Path;

pub struct Storage {
    conn: Connection,
    /// true, если при загрузке схема была приведена к новой стандартной версии.
    pub schema_migrated: bool,
}

impl Storage {
    pub fn open<P: AsRef<Path>>(path: P) -> rusqlite::Result<Storage> {
        let conn = Connection::open(path)?;
        let s = Storage {
            conn,
            schema_migrated: false,
        };
        s.init()?;
        Ok(s)
    }

    pub fn open_in_memory() -> rusqlite::Result<Storage> {
        let conn = Connection::open_in_memory()?;
        let s = Storage {
            conn,
            schema_migrated: false,
        };
        s.init()?;
        Ok(s)
    }

    fn init(&self) -> rusqlite::Result<()> {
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

    fn replace_all<T: serde::ser::Serialize>(&mut self, table: &str, items: &[T]) -> rusqlite::Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(&format!("DELETE FROM {}", table), [])?;
        for it in items {
            let data = serde_json::to_string(it).unwrap_or_default();
            tx.execute(&format!("INSERT INTO {}(data) VALUES(?1)", table), params![data])?;
        }
        tx.commit()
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
        if territory.schema_version < crate::territory::SCHEMA_VERSION {
            if territory.is_legacy_default() {
                territory = crate::territory::seed_territory();
                schema_changed = true;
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
            let _ = self.save_board(&board);
        }
        board
    }

    pub fn save_board(&mut self, b: &Board) -> rusqlite::Result<()> {
        self.replace_all("rolls", &b.rolls)?;
        self.replace_all("tasks", &b.tasks)?;
        self.replace_all("history", &b.history)?;
        self.set_meta("next_roll", &b.next_roll.to_string())?;
        self.set_meta("next_task", &b.next_task.to_string())?;
        self.set_meta("next_history", &b.next_history.to_string())?;
        self.set_meta("territory", &serde_json::to_string(&b.territory).unwrap_or_default())?;
        Ok(())
    }

    /// Полный сброс базы (используется при импорте резервной копии).
    pub fn reset(&mut self) -> rusqlite::Result<()> {
        self.conn.execute_batch("DELETE FROM rolls; DELETE FROM tasks; DELETE FROM history; DELETE FROM meta;")?;
        Ok(())
    }
}
