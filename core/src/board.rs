//! Состояние приложения и операции над рулонами/заданиями (независимо от UI).

use crate::model::*;
use crate::route::{build_route, Route};
use serde_json::Value;
use std::collections::HashMap;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Board {
    pub rolls: Vec<Roll>,
    pub tasks: Vec<Task>,
    pub history: Vec<HistoryEntry>,
    pub territory: Territory,
    pub next_roll: u32,
    pub next_task: u32,
    pub next_history: u32,
}

/// Демо-рулоны для первого запуска: покрывают все типы мест (стеллаж/уровни, куча, верх/низ).
pub fn demo_rolls(now: i64) -> Vec<Roll> {
    fn r(id: &str, name: &str, color: &str, batch: &str, len: f64, container: &str, storage: StorageKind, section: u32, level: u8, note: &str, now: i64) -> Roll {
        Roll {
            id: id.to_string(),
            name: name.to_string(),
            color: color.to_string(),
            batch: batch.to_string(),
            length_m: len,
            location: Location {
                container: container.to_string(),
                storage,
                section,
                level,
                note: note.to_string(),
            },
            notes: String::new(),
            status: RollStatus::AtPlace,
            created_at: now,
            updated_at: now,
        }
    }
    use StorageKind::*;
    vec![
        r("Р-001", "Лён белый", "белый", "П-2401", 50.0, "К01", Rack, 2, 1, "", now),
        r("Р-002", "Хлопок графит", "графит", "П-2401", 42.0, "К01", Rack, 4, 1, "", now),
        r("Р-003", "Вискоза изумруд", "изумруд", "П-2402", 38.0, "К01", Rack, 7, 2, "", now),
        r("Р-004", "Шёлк айвори", "айвори", "П-2402", 30.0, "К02", Rack, 1, 1, "", now),
        r("Р-005", "Лён песочный", "песочный", "П-2403", 55.0, "К02", Rack, 3, 1, "", now),
        r("Р-006", "Хлопок бордо", "бордо", "П-2403", 47.0, "К02", Rack, 9, 2, "", now),
        r("Р-007", "Вискоза лаванда", "лаванда", "П-2404", 44.0, "К03", Rack, 5, 1, "", now),
        r("Р-008", "Шёлк шоколад", "шоколад", "П-2404", 33.0, "К04", Rack, 6, 1, "", now),
        r("Р-009", "Лён терракот", "терракот", "П-2405", 49.0, "К05", Rack, 1, 1, "", now),
        r("Р-010", "Хлопок олива", "олива", "П-2405", 41.0, "К05", Rack, 8, 2, "", now),
        r("Р-011", "Вискоза сапфир", "сапфир", "П-2406", 36.0, "К06", Rack, 2, 1, "", now),
        r("Р-012", "Шёлк пудра", "пудра", "П-2406", 28.0, "К07", Rack, 4, 1, "", now),
        r("Р-013", "Лён молочный", "молочный", "П-2407", 52.0, "К08", Rack, 10, 3, "", now),
        r("Р-014", "Хлопок ржавчина", "ржавчина", "П-2407", 46.0, "К09", Pile, 1, 1, "у окна", now),
        r("Р-015", "Вискоза мята", "мята", "П-2408", 39.0, "К09", Pile, 1, 1, "у окна", now),
        r("Р-016", "Шёлк слива", "слива", "П-2408", 31.0, "К09", Pile, 1, 1, "проход", now),
        r("Р-017", "Лён индиго", "индиго", "П-2409", 58.0, "К10", Rack, 2, 1, "", now),
        r("Р-018", "Хлопок серая мышь", "серая мышь", "П-2409", 45.0, "К10", Rack, 9, 2, "", now),
    ]
}

impl Board {
    pub fn roll(&self, id: &str) -> Option<&Roll> {
        self.rolls.iter().find(|r| r.id == id)
    }

    pub fn roll_mut(&mut self, id: &str) -> Option<&mut Roll> {
        self.rolls.iter_mut().find(|r| r.id == id)
    }

    pub fn task(&self, id: &str) -> Option<&Task> {
        self.tasks.iter().find(|t| t.id == id)
    }

    pub fn task_mut(&mut self, id: &str) -> Option<&mut Task> {
        self.tasks.iter_mut().find(|t| t.id == id)
    }

    pub fn new_roll_id(&mut self) -> String {
        let id = format!("Р-{:03}", self.next_roll.max(1));
        self.next_roll += 1;
        id
    }

    pub fn add_roll(&mut self, mut roll: Roll, now: i64) -> String {
        if roll.id.trim().is_empty() || self.roll(&roll.id).is_some() {
            roll.id = self.new_roll_id();
        } else {
            // Синхронизируем счётчик, если импортировали/вставили рулон с бОльшим номером.
            if let Some(num) = roll.id.rsplit('-').next().and_then(|n| n.parse::<u32>().ok()) {
                self.next_roll = self.next_roll.max(num + 1);
            }
        }
        roll.created_at = if roll.created_at == 0 { now } else { roll.created_at };
        roll.updated_at = now;
        let id = roll.id.clone();
        self.rolls.push(roll);
        id
    }

    fn hist(&mut self, roll_id: &str, roll_label: &str, at: i64, from: Option<Location>, to: Option<Location>, action: &str, comment: &str) {
        let id = format!("H-{:05}", self.next_history.max(1));
        self.next_history += 1;
        self.history.push(HistoryEntry {
            id,
            roll_id: roll_id.to_string(),
            roll_label: roll_label.to_string(),
            at,
            from,
            to,
            action: action.to_string(),
            comment: comment.to_string(),
        });
    }

    pub fn change_status(&mut self, roll_id: &str, status: RollStatus, comment: &str, now: i64) -> bool {
        let label = match self.roll(roll_id) {
            Some(r) => format!("{} {}", r.id, r.name),
            None => return false,
        };
        if let Some(r) = self.roll_mut(roll_id) {
            if r.status == status && comment.is_empty() {
                return false;
            }
            let old = r.status;
            r.status = status;
            r.updated_at = now;
            self.hist(roll_id, &label, now, None, None, &format!("статус: {} → {}", old.label(), status.label()), comment);
            true
        } else {
            false
        }
    }

    /// Перемещение рулона в другое место (с проверкой допустимости места).
    pub fn move_roll(&mut self, roll_id: &str, to: Location, comment: &str, now: i64) -> Result<(), String> {
        let terr = self.territory.clone();
        validate_location(&terr, &to)?;
        let label = match self.roll(roll_id) {
            Some(r) => format!("{} {}", r.id, r.name),
            None => return Err("Рулон не найден".to_string()),
        };
        let from = {
            let r = self.roll_mut(roll_id).unwrap();
            let old = r.location.clone();
            r.location = to.clone();
            r.status = RollStatus::Moved;
            r.updated_at = now;
            old
        };
        self.hist(roll_id, &label, now, Some(from), Some(to), "перемещение", comment);
        Ok(())
    }

    /// Перемещение нескольких рулонов в одно место.
    pub fn move_rolls(&mut self, ids: &[String], to: Location, comment: &str, now: i64) -> Result<usize, String> {
        let terr = self.territory.clone();
        validate_location(&terr, &to)?;
        let mut n = 0;
        for id in ids {
            if self.move_roll(id, to.clone(), comment, now).is_ok() {
                n += 1;
            }
        }
        Ok(n)
    }

    /// Создаёт активное задание. Повторяющиеся рулоны игнорируются.
    pub fn create_task(&mut self, title: &str, roll_ids: &[String], now: i64) -> String {
        let id = format!("З-{:03}", self.next_task.max(1));
        self.next_task += 1;
        let mut seen = std::collections::HashSet::new();
        let items = roll_ids
            .iter()
            .filter(|r| self.roll(r).is_some() && seen.insert((*r).clone()))
            .map(|r| TaskItem {
                roll_id: r.clone(),
                collected: false,
                collected_at: None,
            })
            .collect::<Vec<_>>();
        self.tasks.push(Task {
            id: id.clone(),
            title: if title.trim().is_empty() { "Сборка".to_string() } else { title.trim().to_string() },
            created_at: now,
            status: TaskStatus::Active,
            finished_at: None,
            items,
        });
        id
    }

    pub fn add_items_to_task(&mut self, task_id: &str, roll_ids: &[String]) -> usize {
        let mut added = 0;
        let valid: Vec<String> = roll_ids.iter().filter(|r| self.roll(r).is_some()).cloned().collect();
        if let Some(t) = self.task_mut(task_id) {
            for r in valid {
                if !t.items.iter().any(|i| i.roll_id == r) {
                    t.items.push(TaskItem { roll_id: r, collected: false, collected_at: None });
                    added += 1;
                }
            }
        }
        added
    }

    /// Удаляет рулон из задания. Возвращает true, если элемент был найден.
    pub fn remove_item_from_task(&mut self, task_id: &str, roll_id: &str) -> bool {
        let before = match self.task(task_id) {
            Some(t) => t.items.len(),
            None => return false,
        };
        if let Some(t) = self.task_mut(task_id) {
            t.items.retain(|i| i.roll_id != roll_id);
        }
        self.task(task_id).map(|t| t.items.len()).unwrap_or(before) < before
    }

    pub fn mark_collected(&mut self, task_id: &str, roll_id: &str, collected: bool, now: i64) -> bool {
        let label = match self.roll(roll_id) {
            Some(r) => format!("{} {}", r.id, r.name),
            None => return false,
        };
        let mut changed = false;
        if let Some(t) = self.task_mut(task_id) {
            if let Some(item) = t.items.iter_mut().find(|i| i.roll_id == roll_id) {
                if item.collected != collected {
                    item.collected = collected;
                    item.collected_at = if collected { Some(now) } else { None };
                    changed = true;
                }
            }
        }
        if changed {
            if let Some(r) = self.roll_mut(roll_id) {
                r.status = if collected { RollStatus::Picking } else { RollStatus::AtPlace };
                r.updated_at = now;
            }
            self.hist(
                roll_id,
                &label,
                now,
                None,
                None,
                if collected { "собран в задании" } else { "снята отметка сборки" },
                task_id,
            );
        }
        changed
    }

    /// Завершение задания: собранные рулоны помечаются «выдан».
    pub fn finish_task(&mut self, task_id: &str, now: i64) -> bool {
        let (collected_ids, all_ids) = match self.task(task_id) {
            Some(t) => (
                t.items.iter().filter(|i| i.collected).map(|i| i.roll_id.clone()).collect::<Vec<_>>(),
                t.items.iter().map(|i| i.roll_id.clone()).collect::<Vec<_>>(),
            ),
            None => return false,
        };
        if let Some(t) = self.task_mut(task_id) {
            t.status = TaskStatus::Done;
            t.finished_at = Some(now);
        }
        for id in &collected_ids {
            let label = self.roll(id).map(|r| format!("{} {}", r.id, r.name)).unwrap_or_default();
            if let Some(r) = self.roll_mut(id) {
                r.status = RollStatus::Issued;
                r.updated_at = now;
            }
            self.hist(id, &label, now, None, None, "выдан по заданию", task_id);
        }
        // Несобранные рулоны возвращаются в статус «на месте».
        for id in all_ids {
            if !collected_ids.contains(&id) {
                if let Some(r) = self.roll_mut(&id) {
                    if r.status == RollStatus::Picking || r.status == RollStatus::Reserved {
                        r.status = RollStatus::AtPlace;
                        r.updated_at = now;
                    }
                }
            }
        }
        true
    }

    pub fn reopen_task(&mut self, task_id: &str, now: i64) -> bool {
        if let Some(t) = self.task_mut(task_id) {
            if t.status == TaskStatus::Done {
                t.status = TaskStatus::Active;
                t.finished_at = None;
                for item in t.items.iter_mut() {
                    item.collected = false;
                    item.collected_at = None;
                }
                // Рулоны, выданные этим заданием, возвращаем в «на месте» только если
                // их статус всё ещё «выдан».
                let ids: Vec<String> = t.items.iter().map(|i| i.roll_id.clone()).collect();
                for id in ids {
                    if let Some(r) = self.roll_mut(&id) {
                        if r.status == RollStatus::Issued {
                            r.status = RollStatus::AtPlace;
                            r.updated_at = now;
                        }
                    }
                }
                return true;
            }
        }
        false
    }

    /// Активные задания (новые сверху).
    pub fn active_tasks(&self) -> Vec<&Task> {
        let mut v: Vec<&Task> = self.tasks.iter().filter(|t| t.status == TaskStatus::Active).collect();
        v.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        v
    }

    /// Маршрут по заданию: только несобранным рулонам.
    pub fn route_for_task(&self, task_id: &str) -> Option<Route> {
        let t = self.task(task_id)?;
        let ids: Vec<String> = t.items.iter().filter(|i| !i.collected).map(|i| i.roll_id.clone()).collect();
        let pairs: Vec<(String, Location)> = ids
            .iter()
            .filter_map(|id| self.roll(id).map(|r| (r.id.clone(), r.location.clone())))
            .collect();
        Some(build_route(&self.territory, &pairs))
    }

    /// Маршрут по произвольному списку рулонов.
    pub fn route_for_rolls(&self, ids: &[String]) -> Route {
        let pairs: Vec<(String, Location)> = ids
            .iter()
            .filter_map(|id| self.roll(id).map(|r| (r.id.clone(), r.location.clone())))
            .collect();
        build_route(&self.territory, &pairs)
    }

    pub fn export_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// Импорт резервной копии: мягкая проверка структуры.
    pub fn import_json(data: &str) -> Result<Board, String> {
        let v: Value = serde_json::from_str(data).map_err(|e| format!("Некорректный JSON: {}", e))?;
        if !v.get("rolls").map(|r| r.is_array()).unwrap_or(false) || v.get("territory").is_none() {
            return Err("В файле нет данных Нейрогрузчика (rolls/territory)".to_string());
        }
        let b: Board = serde_json::from_value(v).map_err(|e| format!("Ошибка чтения данных: {}", e))?;
        Ok(b)
    }

    /// Сводка по контейнерам: сколько рулонов в каждом.
    pub fn counts_by_container(&self) -> HashMap<String, usize> {
        let mut m = HashMap::new();
        for r in &self.rolls {
            *m.entry(r.location.container.clone()).or_insert(0) += 1;
        }
        m
    }
}

/// Проверка корректности места хранения для текущей схемы территории.
pub fn validate_location(t: &Territory, loc: &Location) -> Result<(), String> {
    let c = t.container(&loc.container).ok_or_else(|| format!("Контейнер «{}» не найден на схеме", loc.container))?;
    match c.kind {
        ContainerKind::Small => {
            if loc.storage != StorageKind::Pile {
                return Err(format!("{}: рулоны лежат общей кучей, выберите «общая куча»", c.name));
            }
            if loc.note.chars().count() > 60 {
                return Err("Слишком длинная заметка о месте (максимум 60 символов)".to_string());
            }
        }
        _ => {
            if loc.storage != StorageKind::Rack {
                return Err(format!("{}: у контейнера есть стеллажи, выберите «стеллаж»", c.name));
            }
            let sections = c.sections.max(1);
            if loc.section == 0 || loc.section > sections {
                return Err(format!("{}: секция должна быть от 1 до {}", c.name, sections));
            }
            if loc.level == 0 || loc.level > 3 {
                return Err("Уровень должен быть от 1 до 3 (1 — низ, 2 — средний, 3 — верх)".to_string());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::territory::seed_territory;

    fn fresh_board() -> Board {
        let t = seed_territory();
        let now = 1_700_000_000;
        Board {
            rolls: demo_rolls(now),
            tasks: Vec::new(),
            history: Vec::new(),
            territory: t,
            next_roll: 19,
            next_task: 1,
            next_history: 1,
        }
    }

    #[test]
    fn seed_has_10_containers_and_4_levels_each() {
        let t = seed_territory();
        assert_eq!(t.containers.len(), 10);
        let lower = t.containers.iter().filter(|c| c.kind == ContainerKind::Regular && c.level == 1).count();
        let upper = t.containers.iter().filter(|c| c.kind == ContainerKind::Regular && c.level == 2).count();
        assert_eq!(lower, 4);
        assert_eq!(upper, 4);
        assert_eq!(t.containers.iter().filter(|c| c.kind == ContainerKind::Small).count(), 1);
        assert_eq!(t.containers.iter().filter(|c| c.kind == ContainerKind::Detached).count(), 1);
        assert!(t.approx);
    }

    #[test]
    fn demo_rolls_are_valid_locations() {
        let t = seed_territory();
        for r in demo_rolls(0) {
            validate_location(&t, &r.location).unwrap_or_else(|e| panic!("{}: {}", r.id, e));
        }
    }

    #[test]
    fn add_and_move_roll_records_history() {
        let mut b = fresh_board();
        let id = b.add_roll(
            Roll {
                id: String::new(),
                name: "Тест".into(),
                color: "белый".into(),
                batch: "П-1".into(),
                length_m: 10.0,
                location: Location { container: "К01".into(), storage: StorageKind::Rack, section: 1, level: 1, note: String::new() },
                notes: String::new(),
                status: RollStatus::AtPlace,
                created_at: 0,
                updated_at: 0,
            },
            100,
        );
        assert_eq!(id, "Р-019");
        assert!(b.move_roll(&id, Location { container: "К09".into(), storage: StorageKind::Pile, section: 0, level: 0, note: "у входа".into() }, "переставили", 200).is_ok());
        let r = b.roll(&id).unwrap();
        assert_eq!(r.status, RollStatus::Moved);
        assert_eq!(b.history.len(), 1);
        // Неверное место: секция вне диапазона.
        let bad = b.move_roll(&id, Location { container: "К01".into(), storage: StorageKind::Rack, section: 999, level: 1, note: String::new() }, "", 300);
        assert!(bad.is_err());
        // Маленький контейнер: только куча.
        let bad2 = b.move_roll(&id, Location { container: "К09".into(), storage: StorageKind::Rack, section: 1, level: 1, note: String::new() }, "", 301);
        assert!(bad2.is_err());
    }

    #[test]
    fn task_lifecycle() {
        let mut b = fresh_board();
        let tid = b.create_task("Утро", &["Р-001".into(), "Р-009".into(), "Р-014".into(), "Р-001".into(), "нет-такого".into()], 10);
        let t = b.task(&tid).unwrap();
        assert_eq!(t.items.len(), 3);
        assert!(b.mark_collected(&tid, "Р-001", true, 20));
        assert_eq!(b.roll("Р-001").unwrap().status, RollStatus::Picking);
        assert_eq!(b.task(&tid).unwrap().collected_count(), 1);
        assert!(b.finish_task(&tid, 30));
        assert_eq!(b.task(&tid).unwrap().status, TaskStatus::Done);
        assert_eq!(b.roll("Р-001").unwrap().status, RollStatus::Issued);
        assert_eq!(b.roll("Р-009").unwrap().status, RollStatus::AtPlace);
        assert!(b.active_tasks().is_empty());
        // Повторное открытие.
        assert!(b.reopen_task(&tid, 40));
        assert_eq!(b.task(&tid).unwrap().status, TaskStatus::Active);
        assert_eq!(b.roll("Р-001").unwrap().status, RollStatus::AtPlace);
        assert_eq!(b.task(&tid).unwrap().collected_count(), 0);
    }

    #[test]
    fn remove_item_from_task_works() {
        let mut b = fresh_board();
        let tid = b.create_task("Удаление", &["Р-002".into(), "Р-005".into()], 1);
        assert_eq!(b.task(&tid).unwrap().items.len(), 2);
        assert!(b.remove_item_from_task(&tid, "Р-002"));
        assert!(!b.remove_item_from_task(&tid, "Р-002"));
        assert_eq!(b.task(&tid).unwrap().items.len(), 1);
        assert_eq!(b.task(&tid).unwrap().items[0].roll_id, "Р-005");
        assert!(!b.remove_item_from_task("нет-задания", "Р-005"));
    }

    #[test]
    fn export_import_roundtrip() {
        let mut b = fresh_board();
        b.create_task("Экспорт", &["Р-002".into()], 1);
        let json = b.export_json();
        let b2 = Board::import_json(&json).unwrap();
        assert_eq!(b2.rolls.len(), b.rolls.len());
        assert_eq!(b2.tasks.len(), 1);
        assert!(Board::import_json("{\"foo\":1}").is_err());
    }
}
