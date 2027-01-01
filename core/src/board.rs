//! Состояние приложения и операции над роликами/заданиями (независимо от UI).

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

/// Демо-ролики для первого запуска: покрывают все типы мест (стеллаж/уровни, куча, верх/низ).
pub fn demo_rolls(now: i64) -> Vec<Roll> {
    fn r(id: &str, name: &str, color: &str, batch: &str, len: f64, container: &str, storage: StorageKind, section: u32, level: u8, note: &str, now: i64) -> Roll {
        Roll {
            id: id.to_string(),
            name: name.to_string(),
            color: color.to_string(),
            batch: batch.to_string(),
            length_m: len,
            weight_kg: 0.0,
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

    /// Задания для списка: подстрока `query` (id или название, регистр не важен) и,
    /// при `only_incomplete`, только задания, где остались несобранные ролики.
    pub fn filter_tasks<'a>(&'a self, query: &str, only_incomplete: bool) -> Vec<&'a Task> {
        let q = query.trim().to_lowercase();
        self.tasks
            .iter()
            .filter(|t| {
                (!only_incomplete || t.collected_count() < t.items.len())
                    && (q.is_empty()
                        || t.id.to_lowercase().contains(&q)
                        || t.title.to_lowercase().contains(&q))
            })
            .collect()
    }

    pub fn task(&self, id: &str) -> Option<&Task> {
        self.tasks.iter().find(|t| t.id == id)
    }

    pub fn task_mut(&mut self, id: &str) -> Option<&mut Task> {
        self.tasks.iter_mut().find(|t| t.id == id)
    }

    pub fn new_roll_id(&mut self) -> String {
        loop {
            let id = format!("Р-{:03}", self.next_roll.max(1));
            self.next_roll += 1;
            if self.roll(&id).is_none() {
                return id;
            }
        }
    }

    pub fn add_roll(&mut self, mut roll: Roll, now: i64) -> String {
        if roll.id.trim().is_empty() || self.roll(&roll.id).is_some() {
            roll.id = self.new_roll_id();
        } else {
            // Синхронизируем счётчик, если импортировали/вставили ролик с бОльшим номером.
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
            if r.status == status {
                return false;
            }
            let old = r.status;
            r.status = status;
            r.updated_at = now;
            self.hist(roll_id, &label, now, None, None, &format!("статус: {} -> {}", old.label(), status.label()), comment);
            true
        } else {
            false
        }
    }

    /// Перемещение ролика в другое место (с проверкой допустимости места).
    pub fn move_roll(&mut self, roll_id: &str, to: Location, comment: &str, now: i64) -> Result<(), String> {
        let terr = self.territory.clone();
        validate_location(&terr, &to)?;
        let label = match self.roll(roll_id) {
            Some(r) => format!("{} {}", r.id, r.name),
            None => return Err("Ролик не найден".to_string()),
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

    /// Перемещение нескольких роликов в одно место.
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

    /// Создаёт активное задание. Повторяющиеся ролики игнорируются.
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
            if t.status == TaskStatus::Done {
                return 0;
            }
            for r in valid {
                if !t.items.iter().any(|i| i.roll_id == r) {
                    t.items.push(TaskItem { roll_id: r, collected: false, collected_at: None });
                    added += 1;
                }
            }
        }
        added
    }

    /// Удаляет ролик из задания. Возвращает true, если элемент был найден.
    /// Завершённое задание не изменяется — его нужно сначала открыть снова.
    pub fn remove_item_from_task(&mut self, task_id: &str, roll_id: &str) -> bool {
        let before = match self.task(task_id) {
            Some(t) if t.status != TaskStatus::Done => t.items.len(),
            _ => return false,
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
            if t.status == TaskStatus::Done {
                return false;
            }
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
                if collected {
                    if r.status != RollStatus::Issued {
                        r.status = RollStatus::Picking;
                    }
                } else if r.status == RollStatus::Picking {
                    r.status = RollStatus::AtPlace;
                }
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

    /// Снимает отметку «собран», не меняя статус ролика: отмена шага сборки
    /// не возвращает его к прежнему статусу (в отличие от отмены «Забрал»).
    pub fn undo_collected(&mut self, undo: &CollectedUndo, now: i64) -> bool {
        let label = match self.roll(&undo.roll_id) {
            Some(r) => format!("{} {}", r.id, r.name),
            None => return false,
        };
        let mut changed = false;
        if let Some(t) = self.task_mut(&undo.task_id) {
            if let Some(item) = t.items.iter_mut().find(|i| i.roll_id == undo.roll_id) {
                if item.collected {
                    item.collected = false;
                    item.collected_at = None;
                    changed = true;
                }
            }
        }
        if changed {
            self.hist(
                &undo.roll_id,
                &label,
                now,
                None,
                None,
                "отмена отметки сборки",
                &undo.task_id,
            );
        }
        changed
    }

    /// Отметка «Забрал»: статус «выдан», запись в историю, отметка «собран»
    /// в активных заданиях. Возвращает данные для отмены, либо None если ролик
    /// не найден или уже выдан.
    pub fn take_roll(&mut self, roll_id: &str, now: i64) -> Option<TakeUndo> {
        let (label, prev) = match self.roll(roll_id) {
            Some(r) => (format!("{} {}", r.id, r.name), r.status),
            None => return None,
        };
        if prev == RollStatus::Issued {
            return None;
        }
        let mut task_ids = Vec::new();
        for t in self.tasks.iter_mut() {
            if t.status == TaskStatus::Active {
                for item in t.items.iter_mut() {
                    if item.roll_id == roll_id && !item.collected {
                        item.collected = true;
                        item.collected_at = Some(now);
                        task_ids.push(t.id.clone());
                    }
                }
            }
        }
        if let Some(r) = self.roll_mut(roll_id) {
            r.status = RollStatus::Issued;
            r.updated_at = now;
        }
        let comment = if task_ids.is_empty() {
            String::new()
        } else {
            format!("задание {}", task_ids.join(", "))
        };
        self.hist(
            roll_id,
            &label,
            now,
            None,
            None,
            &format!("забрал: {} -> {}", prev.label(), RollStatus::Issued.label()),
            &comment,
        );
        Some(TakeUndo {
            roll_id: roll_id.to_string(),
            prev_status: prev,
            task_ids,
        })
    }

    /// Ролики ячейки, которые ещё не выданы: та же ячейка, статус не `Issued`.
    /// Порядок — порядок ролей в реестре, чтобы «Забрать всё» шло сверху вниз по списку.
    pub fn rolls_in_cell(&self, at: &Location) -> Vec<String> {
        self.rolls
            .iter()
            .filter(|r| same_cell(&r.location, at) && r.status != RollStatus::Issued)
            .map(|r| r.id.clone())
            .collect()
    }

    /// «Забрал» для всех роликов ячейки: шаг отмены на каждый ролик, поэтому «Отменить»
    /// снимает их по одному и в обратном порядке, как ручные нажатия.
    pub fn take_cell(&mut self, at: &Location, now: i64) -> Vec<TakeUndo> {
        let ids = self.rolls_in_cell(at);
        ids.iter().filter_map(|id| self.take_roll(id, now)).collect()
    }

    /// Возврат ролика на прежнее место при отмене шага. Место не проверяется: оно было
    /// допустимым в момент шага, а схема территории с тех пор могла измениться.
    pub fn restore_roll_location(
        &mut self,
        roll_id: &str,
        location: Location,
        status: RollStatus,
        now: i64,
    ) -> bool {
        let label = match self.roll(roll_id) {
            Some(r) => format!("{} {}", r.id, r.name),
            None => return false,
        };
        let to = location.clone();
        if let Some(r) = self.roll_mut(roll_id) {
            r.location = location;
            r.status = status;
            r.updated_at = now;
        } else {
            return false;
        }
        self.hist(roll_id, &label, now, None, Some(to), "отмена перемещения", "");
        true
    }

    /// Отмена ошибочной отметки «Забрал»: возвращает прежний статус и снимает
    /// отметку «собран» в затронутых активных заданиях.
    pub fn undo_take_roll(&mut self, undo: &TakeUndo, now: i64) -> bool {
        let (label, status) = match self.roll(&undo.roll_id) {
            Some(r) => (format!("{} {}", r.id, r.name), r.status),
            None => return false,
        };
        if status != RollStatus::Issued {
            return false;
        }
        for tid in &undo.task_ids {
            if let Some(t) = self.task_mut(tid) {
                if t.status == TaskStatus::Active {
                    if let Some(item) = t.items.iter_mut().find(|i| i.roll_id == undo.roll_id) {
                        item.collected = false;
                        item.collected_at = None;
                    }
                }
            }
        }
        if let Some(r) = self.roll_mut(&undo.roll_id) {
            r.status = undo.prev_status;
            r.updated_at = now;
        }
        self.hist(
            &undo.roll_id,
            &label,
            now,
            None,
            None,
            &format!("отмена «забрал»: {} -> {}", RollStatus::Issued.label(), undo.prev_status.label()),
            "ошибочная отметка",
        );
        true
    }

    /// Завершение задания: собранные ролики помечаются «выдан».
    /// Повторное завершение уже закрытого задания — без эффекта.
    pub fn finish_task(&mut self, task_id: &str, now: i64) -> bool {
        let (collected_ids, all_ids) = match self.task(task_id) {
            Some(t) if t.status != TaskStatus::Done => (
                t.items.iter().filter(|i| i.collected).map(|i| i.roll_id.clone()).collect::<Vec<_>>(),
                t.items.iter().map(|i| i.roll_id.clone()).collect::<Vec<_>>(),
            ),
            _ => return false,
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
        // Несобранные ролики возвращаются в статус «на месте».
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
        if self.task(task_id).map(|t| t.status == TaskStatus::Done).unwrap_or(false) {
            // Ролики, выданные другими завершёнными заданиями, не трогаем.
            let issued_elsewhere: std::collections::HashSet<String> = self
                .tasks
                .iter()
                .filter(|o| o.id != task_id && o.status == TaskStatus::Done)
                .flat_map(|o| o.items.iter().filter(|i| i.collected).map(|i| i.roll_id.clone()))
                .collect();
            let ids: Vec<String> = match self.task_mut(task_id) {
                Some(t) => {
                    t.status = TaskStatus::Active;
                    t.finished_at = None;
                    for item in t.items.iter_mut() {
                        item.collected = false;
                        item.collected_at = None;
                    }
                    t.items.iter().map(|i| i.roll_id.clone()).collect()
                }
                None => return false,
            };
            for id in ids {
                if issued_elsewhere.contains(&id) {
                    continue;
                }
                if let Some(r) = self.roll_mut(&id) {
                    if r.status == RollStatus::Issued {
                        r.status = RollStatus::AtPlace;
                        r.updated_at = now;
                    }
                }
            }
            return true;
        }
        false
    }

    /// Активные задания (новые сверху).
    pub fn active_tasks(&self) -> Vec<&Task> {
        let mut v: Vec<&Task> = self.tasks.iter().filter(|t| t.status == TaskStatus::Active).collect();
        v.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        v
    }

    /// Суммарный вес роликов задания в килограммах (0 — веса не указаны).
    pub fn task_weight_kg(&self, task_id: &str) -> f64 {
        let t = match self.task(task_id) {
            Some(t) => t,
            None => return 0.0,
        };
        t.items
            .iter()
            .filter_map(|i| self.roll(&i.roll_id))
            .map(|r| r.weight_kg.max(0.0))
            .sum()
    }

    /// Вес ещё не собранных роликов задания — то, что осталось унести.
    pub fn task_remaining_weight_kg(&self, task_id: &str) -> f64 {
        let t = match self.task(task_id) {
            Some(t) => t,
            None => return 0.0,
        };
        t.items
            .iter()
            .filter(|i| !i.collected)
            .filter_map(|i| self.roll(&i.roll_id))
            .map(|r| r.weight_kg.max(0.0))
            .sum()
    }

    /// Маршрут по заданию: только несобранным роликам.
    pub fn route_for_task(&self, task_id: &str) -> Option<Route> {
        let t = self.task(task_id)?;
        let ids: Vec<String> = t.items.iter().filter(|i| !i.collected).map(|i| i.roll_id.clone()).collect();
        let pairs: Vec<(String, Location)> = ids
            .iter()
            .filter_map(|id| self.roll(id).map(|r| (r.id.clone(), r.location.clone())))
            .collect();
        Some(build_route(&self.territory, &pairs))
    }

    /// Подсказка «следующий шаг»: первая остановка маршрута задания, где остались
    /// несобранные ролики. Пустая строка — задание закрыто или всё уже собрано.
    pub fn next_step_hint(&self, task_id: &str) -> String {
        let t = match self.task(task_id) {
            Some(t) => t,
            None => return String::new(),
        };
        if t.status == TaskStatus::Done {
            return String::new();
        }
        let pending = |rid: &String| {
            t.items
                .iter()
                .any(|it| &it.roll_id == rid && !it.collected)
        };
        if let Some(r) = self.route_for_task(task_id) {
            for stop in &r.stops {
                for cell in &stop.cells {
                    let ids: Vec<String> = cell
                        .roll_ids
                        .iter()
                        .filter(|rid| pending(rid))
                        .cloned()
                        .collect();
                    if ids.is_empty() {
                        continue;
                    }
                    let what = if ids.len() == 1 {
                        "1 ролик".to_string()
                    } else {
                        format!("{} ролика(ов)", ids.len())
                    };
                    return format!("{}: забрать {} ({})", cell.code, what, ids.join(", "));
                }
            }
        }
        "Все ролики задания собраны — нажмите «Завершить задание»".to_string()
    }

    /// Маршрут по произвольному списку роликов.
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

    /// Импорт резервной копии с проверкой и нормализацией данных.
    pub fn import_json(data: &str) -> Result<Board, String> {
        let v: Value = serde_json::from_str(data).map_err(|e| format!("Некорректный JSON: {}", e))?;
        if !v.get("rolls").map(|r| r.is_array()).unwrap_or(false) || v.get("territory").is_none() {
            return Err("В файле нет данных Нейрогрузчика (rolls/territory)".to_string());
        }
        let mut b: Board = serde_json::from_value(v).map_err(|e| format!("Ошибка чтения данных: {}", e))?;
        b.normalize()?;
        Ok(b)
    }

    /// Проверяет и приводит импортированные данные к безопасному виду:
    /// убирает дубли и недопустимые значения, чтобы маршрут и UI не ломались на битом JSON.
    fn normalize(&mut self) -> Result<(), String> {
        crate::territory::migrate_legacy_names(&mut self.territory);
        if self.territory.containers.is_empty() {
            return Err("В схеме территории нет ни одного контейнера".to_string());
        }
        if self.territory.warehouse_node().is_none() {
            return Err("В схеме территории нет здания склада".to_string());
        }
        let node_ids: std::collections::HashSet<String> = self.territory.nodes.iter().map(|n| n.id.clone()).collect();
        if node_ids.len() != self.territory.nodes.len() {
            return Err("В схеме территории повторяются узлы".to_string());
        }
        let cont_ids: std::collections::HashSet<String> = self.territory.containers.iter().map(|c| c.id.clone()).collect();
        if cont_ids.len() != self.territory.containers.len() {
            return Err("В схеме территории повторяются контейнеры".to_string());
        }
        self.territory.edges.retain(|e| node_ids.contains(&e.a) && node_ids.contains(&e.b) && e.a != e.b);
        for e in self.territory.edges.iter_mut() {
            e.distance_m = if e.distance_m.is_finite() { e.distance_m.clamp(1.0, 2000.0) } else { 1.0 };
        }
        let mut seen_edges = std::collections::HashSet::new();
        self.territory.edges.retain(|e| {
            let key = if e.a <= e.b { (e.a.clone(), e.b.clone()) } else { (e.b.clone(), e.a.clone()) };
            seen_edges.insert(key)
        });
        let defaults = Settings::default();
        let clamp = |v: f64, def: f64, lo: f64, hi: f64| if v.is_finite() { v.clamp(lo, hi) } else { def };
        let s = &mut self.territory.settings;
        s.walk_speed_m_per_min = clamp(s.walk_speed_m_per_min, defaults.walk_speed_m_per_min, 5.0, 300.0);
        s.climb_penalty_m = clamp(s.climb_penalty_m, defaults.climb_penalty_m, 0.0, 1000.0);
        s.descent_penalty_m = clamp(s.descent_penalty_m, defaults.descent_penalty_m, 0.0, 1000.0);
        s.climb_seconds = clamp(s.climb_seconds, defaults.climb_seconds, 0.0, 3600.0);
        s.descent_seconds = clamp(s.descent_seconds, defaults.descent_seconds, 0.0, 3600.0);

        let mut roll_ids = std::collections::HashSet::new();
        for r in self.rolls.iter_mut() {
            if r.id.trim().is_empty() || !roll_ids.insert(r.id.clone()) {
                return Err(format!("Повторяющийся или пустой номер ролика: «{}»", r.id));
            }
            if !r.length_m.is_finite() || r.length_m < 0.0 {
                r.length_m = 0.0;
            }
            if r.location.storage == StorageKind::Rack {
                r.location.section = r.location.section.max(1);
                r.location.level = r.location.level.max(1);
            }
            if r.location.note.chars().count() > 60 {
                r.location.note = r.location.note.chars().take(60).collect();
            }
            validate_location_for_import(&self.territory, &r.location)
                .map_err(|e| format!("Ролик {}: {}", r.id, e))?;
        }
        for t in self.tasks.iter_mut() {
            let mut seen_items = std::collections::HashSet::new();
            t.items.retain(|i| roll_ids.contains(&i.roll_id) && seen_items.insert(i.roll_id.clone()));
        }
        let max_roll = self.rolls.iter().filter_map(|r| r.id.rsplit('-').next().and_then(|n| n.parse::<u32>().ok())).max().unwrap_or(0);
        self.next_roll = self.next_roll.max(max_roll.saturating_add(1)).max(1);
        let max_task = self.tasks.iter().filter_map(|t| t.id.rsplit('-').next().and_then(|n| n.parse::<u32>().ok())).max().unwrap_or(0);
        self.next_task = self.next_task.max(max_task.saturating_add(1)).max(1);
        self.next_history = self.next_history.max(1);
        Ok(())
    }

    /// Сводка по контейнерам: сколько роликов в каждом.
    pub fn counts_by_container(&self) -> HashMap<String, usize> {
        let mut m = HashMap::new();
        for r in &self.rolls {
            *m.entry(r.location.container.clone()).or_insert(0) += 1;
        }
        m
    }
}

/// Проверка места при импорте: программа не должна отвергать данные, которые сама
/// экспортировала. Контейнер и вид хранения проверяются, а отсек/полка вне текущих
/// параметров контейнера допускаются — такие ролики видны на схеме отдельным блоком.
pub fn validate_location_for_import(t: &Territory, loc: &Location) -> Result<(), String> {
    let c = t
        .container(&loc.container)
        .ok_or_else(|| format!("Контейнер «{}» не найден на схеме", loc.container))?;
    match c.kind {
        ContainerKind::Small => {
            if loc.storage != StorageKind::Pile {
                return Err(format!(
                    "{}: ролики лежат общей кучей, выберите «общая куча»",
                    c.name
                ));
            }
        }
        _ => {
            if loc.storage != StorageKind::Rack {
                return Err(format!("{}: у контейнера есть стеллажи, выберите «стеллаж»", c.name));
            }
        }
    }
    Ok(())
}

/// Ролик, чьё место выходит за настроенные отсеки/полки контейнера.
#[derive(Clone, Debug, PartialEq)]
pub struct RollOutside {
    pub roll_id: String,
    pub section: u32,
    pub level: u8,
}

/// Данные для отмены отметки «Забрал».
#[derive(Clone, Debug, PartialEq)]
pub struct TakeUndo {
    pub roll_id: String,
    pub prev_status: RollStatus,
    /// Активные задания, в которых ролик был отмечен «собран».
    pub task_ids: Vec<String>,
}

/// Данные для отмены отметки «собран» в задании. Статус ролика сюда не входит:
/// отмена отметки не должна откатывать его к прежнему значению.
#[derive(Clone, Debug, PartialEq)]
pub struct CollectedUndo {
    pub task_id: String,
    pub roll_id: String,
}

/// Рёбра, чья длина отличается от снимка `before`: (идентификатор, метры до правки).
fn changed_edges(
    territory: &crate::model::Territory,
    before: &[(String, f64)],
) -> Vec<(String, f64)> {
    before
        .iter()
        .filter(|(id, meters)| {
            territory
                .edges
                .iter()
                .any(|e| &e.id == id && (e.distance_m - meters).abs() > 1e-9)
        })
        .cloned()
        .collect()
}

/// Данные для отмены правки отсеков/полок: прежние значения по контейнерам.
#[derive(Clone, Debug, PartialEq)]
pub struct ContainerParamsUndo {
    /// (идентификатор контейнера, отсеки, полки)
    pub prev: Vec<(String, u32, u32)>,
}

/// Данные для отмены правки расстояний: прежние длины изменённых рёбер.
#[derive(Clone, Debug, PartialEq)]
pub struct EdgeDistanceUndo {
    /// Подпись шага для интерфейса: «расстояние К05», «лестница 1 → 2 этаж».
    pub label: String,
    /// (идентификатор ребра, метры до правки)
    pub prev: Vec<(String, f64)>,
}

impl Board {
    /// Массовая настройка отсеков и полок: `ids` пуст — все контейнеры.
    /// `None` — параметр не меняется, `Some` — новое значение.
    pub fn set_container_params(
        &mut self,
        ids: &[String],
        bays: Option<u32>,
        shelves: Option<u32>,
    ) -> Result<usize, String> {
        if let Some(b) = bays {
            if b == 0 || b > MAX_BAYS {
                return Err(format!("Отсеков может быть от 1 до {}", MAX_BAYS));
            }
        }
        if let Some(s) = shelves {
            if s == 0 || s > MAX_SHELVES {
                return Err(format!("Полок может быть от 1 до {}", MAX_SHELVES));
            }
        }
        let mut changed = 0;
        for c in self.territory.containers.iter_mut() {
            if !ids.is_empty() && !ids.iter().any(|i| i == &c.id) {
                continue;
            }
            if let Some(b) = bays {
                c.sections = b;
            }
            if let Some(s) = shelves {
                c.shelves = s;
            }
            changed += 1;
        }
        Ok(changed)
    }

    /// `set_container_params` с данными для отмены. Возвращает число затронутых
    /// контейнеров и шаг отмены, если значения действительно изменились.
    pub fn set_container_params_undoable(
        &mut self,
        ids: &[String],
        bays: Option<u32>,
        shelves: Option<u32>,
    ) -> Result<(usize, Option<ContainerParamsUndo>), String> {
        let before: Vec<(String, u32, u32)> = self
            .territory
            .containers
            .iter()
            .filter(|c| ids.is_empty() || ids.iter().any(|i| i == &c.id))
            .map(|c| (c.id.clone(), c.sections, c.shelves))
            .collect();
        let changed = self.set_container_params(ids, bays, shelves)?;
        let prev: Vec<(String, u32, u32)> = before
            .into_iter()
            .filter(|(id, bays, shelves)| {
                self.territory
                    .container(id)
                    .map(|c| c.sections != *bays || c.shelves != *shelves)
                    .unwrap_or(false)
            })
            .collect();
        let undo = (!prev.is_empty()).then_some(ContainerParamsUndo { prev });
        Ok((changed, undo))
    }

    /// Возвращает контейнерам прежние отсеки и полки.
    pub fn undo_container_params(&mut self, undo: &ContainerParamsUndo) -> bool {
        let mut changed = false;
        for (id, bays, shelves) in &undo.prev {
            if let Some(c) = self.territory.containers.iter_mut().find(|c| &c.id == id) {
                if c.sections != *bays || c.shelves != *shelves {
                    c.sections = *bays;
                    c.shelves = *shelves;
                    changed = true;
                }
            }
        }
        changed
    }

    /// `set_warehouse_distance_m` с данными для отмены.
    pub fn set_warehouse_distance_undoable(
        &mut self,
        container_id: &str,
        meters: f64,
    ) -> Option<EdgeDistanceUndo> {
        let before = self.territory.edge_distances();
        if !self.territory.set_warehouse_distance_m(container_id, meters) {
            return None;
        }
        let name = self
            .territory
            .container(container_id)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| container_id.to_string());
        Some(EdgeDistanceUndo {
            label: format!("расстояние {name}"),
            prev: changed_edges(&self.territory, &before),
        })
    }

    /// `set_stairs_m` с данными для отмены.
    pub fn set_stairs_undoable(&mut self, meters: f64) -> Option<EdgeDistanceUndo> {
        let before = self.territory.edge_distances();
        if !self.territory.set_stairs_m(meters) {
            return None;
        }
        Some(EdgeDistanceUndo {
            label: "лестница 1 → 2 этаж".to_string(),
            prev: changed_edges(&self.territory, &before),
        })
    }

    /// Возвращает рёбра к прежним длинам.
    pub fn undo_edge_distances(&mut self, undo: &EdgeDistanceUndo) -> bool {
        self.territory.restore_edge_distances(&undo.prev)
    }

    /// Ролики контейнера, чьи отсек или полка выходят за настроенные параметры.
    /// Сетка схемы такие ячейки не рисует, поэтому их нужно показывать отдельно.
    pub fn rolls_outside_params(&self, container_id: &str) -> Vec<RollOutside> {
        let c = match self.territory.container(container_id) {
            Some(c) => c,
            None => return Vec::new(),
        };
        if !c.kind.has_racks() {
            return Vec::new();
        }
        let bays = c.bays();
        let shelves = c.shelf_count();
        self.rolls
            .iter()
            .filter(|r| r.location.container == c.id && r.location.storage == StorageKind::Rack)
            .filter(|r| {
                r.location.section == 0
                    || r.location.section > bays
                    || r.location.level == 0
                    || r.location.level as u32 > shelves
            })
            .map(|r| RollOutside {
                roll_id: r.id.clone(),
                section: r.location.section,
                level: r.location.level,
            })
            .collect()
    }
}

/// Проверка корректности места хранения для текущей схемы территории.
/// Одна ли это ячейка: у стеллажа совпадают контейнер, отсек и полка, у кучи — только
/// контейнер (отсек и полка у кучи нулевые, ролики различаются подписью).
pub fn same_cell(a: &Location, b: &Location) -> bool {
    a.container == b.container
        && a.storage == b.storage
        && match a.storage {
            StorageKind::Rack => a.section == b.section && a.level == b.level,
            StorageKind::Pile => true,
        }
}

pub fn validate_location(t: &Territory, loc: &Location) -> Result<(), String> {
    let c = t.container(&loc.container).ok_or_else(|| format!("Контейнер «{}» не найден на схеме", loc.container))?;
    match c.kind {
        ContainerKind::Small => {
            if loc.storage != StorageKind::Pile {
                return Err(format!("{}: ролики лежат общей кучей, выберите «общая куча»", c.name));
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
            let shelves = c.shelf_count();
            if loc.level == 0 || loc.level as u32 > shelves {
                return Err(format!(
                    "{}: полка должна быть от 1 до {}",
                    c.name, shelves
                ));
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
    fn task_weight_sums_rolls_and_tracks_remaining() {
        let mut b = fresh_board();
        let ids: Vec<String> = b.rolls.iter().take(2).map(|r| r.id.clone()).collect();
        assert_eq!(ids.len(), 2);
        b.roll_mut(&ids[0]).unwrap().weight_kg = 12.5;
        b.roll_mut(&ids[1]).unwrap().weight_kg = 7.5;
        let t = b.create_task("Вес", &ids, 1_700_000_000);
        assert!((b.task_weight_kg(&t) - 20.0).abs() < 1e-9);
        assert!((b.task_remaining_weight_kg(&t) - 20.0).abs() < 1e-9);
        assert!(b.mark_collected(&t, &ids[0], true, 1_700_000_000));
        assert!((b.task_remaining_weight_kg(&t) - 7.5).abs() < 1e-9, "собранный ролик не должен считаться");
        assert!((b.task_weight_kg(&t) - 20.0).abs() < 1e-9);
        assert_eq!(b.task_weight_kg("нет-такого"), 0.0);
    }

    #[test]
    fn filter_tasks_by_title_and_id() {
        let mut b = fresh_board();
        let a = b.create_task("Заказ 42", &[], 1_700_000_000);
        let _c = b.create_task("Сборка утра", &[], 1_700_000_000);
        let hit = b.filter_tasks("заказ", false);
        assert_eq!(hit.len(), 1, "по названию");
        assert_eq!(hit[0].id, a);
        assert_eq!(b.filter_tasks(&a.to_lowercase(), false).len(), 1, "по id");
        assert_eq!(b.filter_tasks("  ", false).len(), b.tasks.len(), "пустой запрос — все");
        assert!(b.filter_tasks("нет такого", false).is_empty());
    }

    #[test]
    fn filter_tasks_only_incomplete_skips_fully_collected() {
        let mut b = fresh_board();
        let ids: Vec<String> = b.rolls.iter().take(2).map(|r| r.id.clone()).collect();
        let t = b.create_task("Полный", &ids, 1_700_000_000);
        for id in &ids {
            assert!(b.mark_collected(&t, id, true, 1_700_000_000));
        }
        let partial = b.create_task("Частичный", &ids[..1], 1_700_000_000);
        let open = b.filter_tasks("", true);
        assert!(open.iter().all(|x| x.id != t), "собранное задание скрыто");
        assert!(open.iter().any(|x| x.id == partial), "частичное задание видно");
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
                weight_kg: 0.0,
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
    fn done_task_is_immutable() {
        let mut b = fresh_board();
        let tid = b.create_task("Закрыть", &["Р-001".into(), "Р-002".into()], 10);
        assert!(b.mark_collected(&tid, "Р-001", true, 20));
        let hist_before = b.history.len();
        assert!(b.finish_task(&tid, 30));
        assert!(!b.finish_task(&tid, 31));
        assert_eq!(b.history.len(), hist_before + 1);
        assert!(!b.mark_collected(&tid, "Р-001", false, 40));
        assert!(!b.mark_collected(&tid, "Р-002", true, 41));
        assert_eq!(b.roll("Р-001").unwrap().status, RollStatus::Issued);
        assert_eq!(b.roll("Р-002").unwrap().status, RollStatus::AtPlace);
        assert_eq!(b.add_items_to_task(&tid, &["Р-003".into()]), 0);
        assert!(!b.remove_item_from_task(&tid, "Р-002"));
        assert_eq!(b.task(&tid).unwrap().items.len(), 2);
    }

    #[test]
    fn reopen_does_not_touch_rolls_issued_by_other_task() {
        let mut b = fresh_board();
        let ta = b.create_task("A", &["Р-001".into(), "Р-002".into()], 10);
        let tb = b.create_task("B", &["Р-001".into()], 11);
        assert!(b.mark_collected(&ta, "Р-001", true, 20));
        assert!(b.finish_task(&ta, 30));
        assert!(b.reopen_task(&ta, 40));
        assert_eq!(b.roll("Р-001").unwrap().status, RollStatus::AtPlace);
        assert_eq!(b.roll("Р-002").unwrap().status, RollStatus::AtPlace);
        assert!(b.mark_collected(&tb, "Р-001", true, 50));
        assert!(b.finish_task(&tb, 60));
        assert_eq!(b.roll("Р-001").unwrap().status, RollStatus::Issued);
        assert!(b.mark_collected(&ta, "Р-001", true, 61));
        assert!(b.finish_task(&ta, 62));
        assert!(b.reopen_task(&ta, 63));
        assert_eq!(b.roll("Р-001").unwrap().status, RollStatus::Issued);
    }

    #[test]
    fn new_roll_id_skips_existing() {
        let mut b = fresh_board();
        b.next_roll = 5;
        let id = b.add_roll(
            Roll {
                id: String::new(),
                name: "Новый".into(),
                color: "белый".into(),
                batch: "П-1".into(),
                length_m: 10.0,
                weight_kg: 0.0,
                location: Location { container: "К01".into(), storage: StorageKind::Rack, section: 1, level: 1, note: String::new() },
                notes: String::new(),
                status: RollStatus::AtPlace,
                created_at: 0,
                updated_at: 0,
            },
            1,
        );
        assert_ne!(id, "Р-005");
        assert_eq!(b.rolls.iter().filter(|r| r.id == id).count(), 1);
    }

    #[test]
    fn import_rejects_broken_data_and_sanitizes_bad_territory() {
        let bad = serde_json::json!({
            "rolls": [], "tasks": [], "history": [],
            "territory": {"nodes": [], "edges": [], "containers": [], "settings": {}},
            "next_roll": 1, "next_task": 1, "next_history": 1
        });
        assert!(Board::import_json(&bad.to_string()).is_err());

        let mut b = fresh_board();
        b.rolls[0].location.container = "нет-такого".into();
        assert!(Board::import_json(&b.export_json()).is_err());

        let mut b = fresh_board();
        b.rolls[1].id = b.rolls[0].id.clone();
        assert!(Board::import_json(&b.export_json()).is_err());

        let mut b = fresh_board();
        b.territory.edges[0].distance_m = -1000.0;
        b.territory.settings.climb_penalty_m = -5.0;
        let imported = Board::import_json(&b.export_json()).unwrap();
        assert!(imported.territory.edges.iter().all(|e| e.distance_m >= 1.0));
        assert!(imported.territory.settings.climb_penalty_m >= 0.0);
        let r = imported.route_for_rolls(&["Р-003".into()]);
        assert_eq!(r.stops.len(), 1);
        assert_eq!(r.unreachable.len(), 0);
    }

    /// Ячейка стеллажа с роликами из демо-данных: (контейнер, отсек, полка).
    fn demo_rack_cell(b: &Board) -> Location {
        b.rolls
            .iter()
            .map(|r| r.location.clone())
            .find(|l| l.storage == StorageKind::Rack)
            .expect("в демо-данных есть ролик на стеллаже")
    }

    #[test]
    fn rolls_in_cell_takes_only_that_cell() {
        let b = fresh_board();
        let at = demo_rack_cell(&b);
        let ids = b.rolls_in_cell(&at);
        assert!(!ids.is_empty(), "в демо-ячейке есть ролики");
        for id in &ids {
            let r = b.roll(id).unwrap();
            assert_eq!(r.location.container, at.container, "{id}: другой контейнер");
            assert_eq!(r.location.storage, at.storage, "{id}: другой вид хранения");
            assert_eq!(r.location.section, at.section, "{id}: другой отсек");
            assert_eq!(r.location.level, at.level, "{id}: другая полка");
            assert_ne!(r.status, RollStatus::Issued, "{id}: уже выдан");
        }
        let expected = b
            .rolls
            .iter()
            .filter(|r| same_cell(&r.location, &at) && r.status != RollStatus::Issued)
            .count();
        assert_eq!(ids.len(), expected, "ровно ролики этой ячейки");
        let other = b
            .rolls
            .iter()
            .find(|r| !same_cell(&r.location, &at))
            .map(|r| r.id.clone());
        if let Some(other) = other {
            assert!(!ids.contains(&other), "чужой ролик в списке ячейки");
        }
    }

    /// Две разные ячейки одного стеллажа: (первая, вторая). Нужны, чтобы проверить
    /// разделение по полке и «забрать всё» больше одного ролика.
    fn two_cells(b: &Board) -> (Location, Location) {
        let base = demo_rack_cell(b);
        let c = b.territory.container(&base.container).expect("контейнер есть");
        let first = Location {
            container: base.container.clone(),
            storage: StorageKind::Rack,
            section: 1,
            level: 1,
            note: String::new(),
        };
        let second = if c.shelf_count() >= 2 {
            Location {
                level: 2,
                ..first.clone()
            }
        } else {
            Location {
                section: 2.min(c.bays().max(2)),
                ..first.clone()
            }
        };
        assert_ne!(
            (first.section, first.level),
            (second.section, second.level),
            "ячейки должны различаться"
        );
        (first, second)
    }

    #[test]
    fn rolls_in_cell_separates_cells_and_takes_every_roll() {
        let mut b = fresh_board();
        let (first, second) = two_cells(&b);
        let ids: Vec<String> = b.rolls.iter().take(3).map(|r| r.id.clone()).collect();
        let now = 1_700_000_400;
        for id in ids.iter().take(2) {
            b.move_roll(id, first.clone(), "", now).expect("первая ячейка");
        }
        b.move_roll(&ids[2], second.clone(), "", now)
            .expect("вторая ячейка");

        let in_cell = b.rolls_in_cell(&first);
        assert_eq!(in_cell.len(), 2, "в ячейке ровно два ролика: {in_cell:?}");
        assert_eq!(in_cell, vec![ids[0].clone(), ids[1].clone()]);
        assert!(
            !in_cell.contains(&ids[2]),
            "ролик с другой полки не должен попасть в ячейку"
        );

        let undos = b.take_cell(&first, now + 1);
        assert_eq!(undos.len(), 2, "забираются оба ролика ячейки");
        assert_ne!(
            b.roll(&ids[2]).unwrap().status,
            RollStatus::Issued,
            "ролик с другой полки не забран"
        );
    }

    #[test]
    fn take_cell_issues_every_roll_and_undo_returns_one_by_one() {
        let mut b = fresh_board();
        let at = demo_rack_cell(&b);
        // Ячейка из двух роликов: на одном не видно ни «по одному», ни обратного порядка.
        if b.rolls_in_cell(&at).len() < 2 {
            let donor = b
                .rolls
                .iter()
                .position(|r| !same_cell(&r.location, &at))
                .expect("есть ролик вне этой ячейки");
            b.rolls[donor].location = at.clone();
        }
        assert!(b.rolls_in_cell(&at).len() >= 2, "нужно минимум два ролика в ячейке");
        let ids = b.rolls_in_cell(&at);
        let undos = b.take_cell(&at, 1_700_000_100);
        assert_eq!(undos.len(), ids.len(), "шаг отмены на каждый ролик");
        for id in &ids {
            assert_eq!(b.roll(id).unwrap().status, RollStatus::Issued, "{id} выдан");
        }
        assert!(b.rolls_in_cell(&at).is_empty(), "второй раз забирать нечего");
        // Отмена идёт по одному: после каждого шага в ячейке на один ролик больше.
        for (step, u) in undos.iter().rev().enumerate() {
            assert!(b.undo_take_roll(u, 1_700_000_200), "отмена {}", u.roll_id);
            assert_ne!(b.roll(&u.roll_id).unwrap().status, RollStatus::Issued);
            assert_eq!(
                b.rolls_in_cell(&at).len(),
                step + 1,
                "после отмены {} в ячейке {} роликов",
                u.roll_id,
                step + 1
            );
        }
        assert_eq!(b.rolls_in_cell(&at).len(), ids.len(), "все вернулись в ячейку");
    }

    #[test]
    fn same_cell_pile_matches_whole_container() {
        let mut b = fresh_board();
        let pile = b
            .rolls
            .iter()
            .map(|r| r.location.clone())
            .find(|l| l.storage == StorageKind::Pile)
            .expect("в демо-данных есть ролик в куче");
        let mut other = pile.clone();
        other.note = "у входа".to_string();
        assert!(same_cell(&pile, &other), "куча — весь контейнер");
        let mut rack_neighbour = pile.clone();
        rack_neighbour.storage = StorageKind::Rack;
        rack_neighbour.section = 1;
        rack_neighbour.level = 1;
        assert!(!same_cell(&pile, &rack_neighbour), "стеллаж и куча — разные ячейки");
        let taken = b.take_cell(&pile, 1_700_000_300);
        assert_eq!(taken.len(), b.rolls.iter().filter(|r| r.location.storage == StorageKind::Pile).count());
    }

    #[test]
    fn take_roll_marks_issued_history_and_task_progress() {
        let mut b = fresh_board();
        let tid = b.create_task("Сборка", &["Р-001".into(), "Р-002".into()], 10);
        let hist_before = b.history.len();
        let undo = b.take_roll("Р-001", 20).expect("take_roll");
        assert_eq!(undo.prev_status, RollStatus::AtPlace);
        assert_eq!(undo.task_ids, vec![tid.clone()]);
        assert_eq!(b.roll("Р-001").unwrap().status, RollStatus::Issued);
        assert_eq!(b.task(&tid).unwrap().collected_count(), 1);
        assert_eq!(b.history.len(), hist_before + 1);
        assert!(b.history.last().unwrap().action.contains("забрал"));
        // Повторный «забрал» уже выданного ролика — без эффекта.
        assert!(b.take_roll("Р-001", 21).is_none());
        assert_eq!(b.history.len(), hist_before + 1);
        // Отмена.
        assert!(b.undo_take_roll(&undo, 30));
        assert_eq!(b.roll("Р-001").unwrap().status, RollStatus::AtPlace);
        assert_eq!(b.task(&tid).unwrap().collected_count(), 0);
        assert_eq!(b.history.len(), hist_before + 2);
        assert!(b.history.last().unwrap().action.contains("отмена"));
        assert!(!b.undo_take_roll(&undo, 31));
        assert!(b.take_roll("нет-такого", 40).is_none());
    }

    #[test]
    fn undo_take_restores_previous_status() {
        let mut b = fresh_board();
        assert!(b.change_status("Р-003", RollStatus::Reserved, "резерв", 5));
        let undo = b.take_roll("Р-003", 6).expect("take_roll");
        assert_eq!(undo.prev_status, RollStatus::Reserved);
        assert_eq!(b.roll("Р-003").unwrap().status, RollStatus::Issued);
        assert!(b.undo_take_roll(&undo, 7));
        assert_eq!(b.roll("Р-003").unwrap().status, RollStatus::Reserved);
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

    #[test]
    fn next_step_points_to_first_unpicked_stop() {
        let mut b = fresh_board();
        let tid = b.create_task("Шаг", &["Р-001".into(), "Р-002".into()], 10);
        let hint = b.next_step_hint(&tid);
        assert!(hint.contains("забрать"), "подсказка о шаге: {hint}");
        assert!(hint.contains(" / С"), "место названо кодом ячейки: {hint}");
        assert!(hint.contains("Р-001") || hint.contains("Р-002"), "ролики названы: {hint}");

        // Собранный ролик из подсказки исчезает.
        let first = if hint.contains("Р-001") { "Р-001" } else { "Р-002" };
        assert!(b.mark_collected(&tid, first, true, 20));
        let hint2 = b.next_step_hint(&tid);
        assert!(!hint2.contains(first), "собранный ролик не предлагается: {hint2}");
    }

    #[test]
    fn next_step_hint_pile_uses_pile_code() {
        let mut b = fresh_board();
        let pile_roll = b
            .rolls
            .iter()
            .find(|r| r.location.storage == StorageKind::Pile)
            .map(|r| r.id.clone())
            .expect("в демо есть ролик в куче");
        let tid = b.create_task("Куча", &[pile_roll.clone()], 10);
        let hint = b.next_step_hint(&tid);
        assert!(hint.contains("Общая куча"), "куча названа кучей: {hint}");
        assert!(!hint.contains("отсек 1"), "нет выдуманного отсека: {hint}");
        assert!(hint.contains(&pile_roll), "ролик назван: {hint}");
    }

    #[test]
    fn import_accepts_own_export_after_params_reduced() {
        let mut b = fresh_board();
        let ids: Vec<String> = b.territory.containers.iter().map(|c| c.id.clone()).collect();
        assert!(b.set_container_params(&ids, Some(1), Some(1)).is_ok());
        let json = b.export_json();
        let b2 = Board::import_json(&json).expect("свой экспорт обязан импортироваться");
        assert_eq!(b2.rolls.len(), b.rolls.len(), "ролики не потеряны при импорте");
    }

    #[test]
    fn rolls_outside_params_lists_rolls_beyond_limits() {
        let mut b = fresh_board();
        let cid = b
            .territory
            .containers
            .iter()
            .find(|c| c.kind.has_racks())
            .map(|c| c.id.clone())
            .expect("есть контейнер со стеллажами");
        let ids = vec![cid.clone()];
        assert!(b.set_container_params(&ids, Some(1), Some(1)).is_ok());
        let outside = b.rolls_outside_params(&cid);
        assert!(!outside.is_empty(), "ролики вне пределов найдены");
        assert!(outside.iter().all(|r| r.section > 1 || r.level > 1));
        assert!(b.set_container_params(&ids, Some(99), Some(9)).is_ok());
        assert!(
            b.rolls_outside_params(&cid).is_empty(),
            "после возврата пределов блок пуст"
        );
    }

    #[test]
    fn next_step_empty_when_done() {
        let mut b = fresh_board();
        let tid = b.create_task("Шаг", &["Р-001".into()], 10);
        assert!(!b.next_step_hint(&tid).is_empty());
        assert!(b.mark_collected(&tid, "Р-001", true, 20));
        assert!(b.finish_task(&tid, 30));
        assert!(b.next_step_hint(&tid).is_empty(), "закрытое задание без подсказки");
        assert!(b.next_step_hint("нет-задания").is_empty());
    }

    #[test]
    fn container_params_apply_to_all_and_to_selected() {
        let mut b = fresh_board();
        let total = b.territory.containers.len();
        assert_eq!(b.set_container_params(&[], Some(7), Some(2)).unwrap(), total);
        assert!(b.territory.containers.iter().all(|c| c.sections == 7 && c.shelves == 2));

        let ids = vec!["К01".to_string(), "К05".to_string()];
        assert_eq!(b.set_container_params(&ids, Some(3), None).unwrap(), 2);
        assert_eq!(b.territory.container("К01").unwrap().sections, 3);
        assert_eq!(b.territory.container("К05").unwrap().sections, 3);
        assert_eq!(b.territory.container("К02").unwrap().sections, 7, "остальные не тронуты");
        assert_eq!(b.territory.container("К01").unwrap().shelves, 2, "полки не сбрасываются");

        assert_eq!(b.set_container_params(&ids, None, Some(4)).unwrap(), 2);
        assert_eq!(b.territory.container("К05").unwrap().shelves, 4);
    }

    #[test]
    fn container_params_reject_bad_values() {
        let mut b = fresh_board();
        assert!(b.set_container_params(&[], Some(0), None).is_err());
        assert!(b.set_container_params(&[], Some(MAX_BAYS + 1), None).is_err());
        assert!(b.set_container_params(&[], None, Some(0)).is_err());
        assert!(b.set_container_params(&[], None, Some(MAX_SHELVES + 1)).is_err());
        assert_eq!(b.territory.container("К01").unwrap().shelves, 3, "отказ ничего не меняет");
    }

    #[test]
    fn location_level_is_checked_against_container_shelves() {
        let mut b = fresh_board();
        b.set_container_params(&["К01".to_string()], None, Some(2)).unwrap();
        let two = Location { container: "К01".into(), storage: StorageKind::Rack, section: 1, level: 2, note: String::new() };
        assert!(validate_location(&b.territory, &two).is_ok());
        let three = Location { container: "К01".into(), storage: StorageKind::Rack, section: 1, level: 3, note: String::new() };
        let err = validate_location(&b.territory, &three).unwrap_err();
        assert!(err.contains("от 1 до 2"), "сообщение объясняет предел: {err}");

        b.set_container_params(&["К01".to_string()], None, Some(5)).unwrap();
        assert!(validate_location(&b.territory, &three).is_ok(), "пятая полка разрешает уровень 3");
    }

    #[test]
    fn old_territory_json_getsthree_shelves_by_default() {
        let mut t = seed_territory();
        let mut v: Value = serde_json::to_value(&t).unwrap();
        for c in v["containers"].as_array_mut().unwrap() {
            c.as_object_mut().unwrap().remove("shelves");
        }
        t = serde_json::from_value(v).unwrap();
        assert!(t.containers.iter().all(|c| c.shelves == 3), "старый JSON читается как 3 полки");
    }
}
