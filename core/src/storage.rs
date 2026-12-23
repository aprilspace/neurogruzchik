//! Локальное хранилище на SQLite (rusqlite, bundled — без системной libsqlite3).

use crate::board::Board;
use crate::model::*;
use rusqlite::{params, Connection};
use std::path::Path;

pub struct Storage {
    conn: Connection,
    /// true, если при загрузке схема была приведена к новой стандартной версии.
    pub schema_migrated: bool,
    /// Схема заменена целиком (а не только входы подтянуты).
    pub schema_replaced: bool,
}

impl Storage {
    pub fn open<P: AsRef<Path>>(path: P) -> rusqlite::Result<Storage> {
        let conn = Connection::open(path)?;
        let s = Storage {
            conn,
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
            schema_migrated: false,
            schema_replaced: false,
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
