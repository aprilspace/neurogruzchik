//! История отмен: стек обратимых шагов пользователя (бэклог «Следующие задачи», п. 1).
//!
//! Шаг хранит только данные, нужные для возврата, — не копию доски. Память на шаг:
//! перемещение — `Location` (контейнер, тип места, секция, уровень, заметка) плюс два
//! поля, «Забрал» — идентификатор, статус и список заданий. При лимите 20 шагов это
//! единицы килобайт, поэтому ограничение по памяти не нужно, нужно ограничение по длине.

use crate::board::{Board, TakeUndo};
use crate::model::{Location, RollStatus};

/// Снимок правок схемы: расстояния рёбер и параметры отсеков/полок контейнеров.
/// Хранится только разница с состоянием после шага, поэтому шаг — это несколько
/// десятков байт, а не копия всей территории.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TerritorySnapshot {
    pub edges: Vec<(String, f64)>,
    pub containers: Vec<(String, u32, u32)>,
}

impl TerritorySnapshot {
    /// Полный снимок: вызывается до правки, результат отдаётся в `record_territory`.
    pub fn capture(board: &Board) -> Self {
        Self {
            edges: board.territory.edges.iter().map(|e| (e.id.clone(), e.distance_m)).collect(),
            containers: board.territory.containers.iter().map(|c| (c.id.clone(), c.sections, c.shelves)).collect(),
        }
    }

    /// Оставляет только то, что действительно изменилось после шага.
    pub fn changed_since(&self, board: &Board) -> Self {
        let edges = self
            .edges
            .iter()
            .filter(|(id, d)| {
                board
                    .territory
                    .edges
                    .iter()
                    .find(|e| &e.id == id)
                    .is_some_and(|e| (e.distance_m - d).abs() > 1e-9)
            })
            .cloned()
            .collect();
        let containers = self
            .containers
            .iter()
            .filter(|(id, bays, shelves)| {
                board
                    .territory
                    .containers
                    .iter()
                    .find(|c| &c.id == id)
                    .is_some_and(|c| c.sections != *bays || c.shelves != *shelves)
            })
            .cloned()
            .collect();
        Self { edges, containers }
    }

    pub fn is_empty(&self) -> bool {
        self.edges.is_empty() && self.containers.is_empty()
    }
}

/// Обратимый шаг пользователя.
#[derive(Clone, Debug, PartialEq)]
pub enum UndoStep {
    /// Перемещение ролика: куда он шёл и с каким статусом был до шага.
    Moved { roll_id: String, from: Location, status: RollStatus },
    /// «Забрал»: возврат статуса и снятие отметки «собран» в заданиях.
    Taken(TakeUndo),
    /// Правка схемы: прежние расстояния рёбер и параметры отсеков/полок.
    Territory(TerritorySnapshot),
}

impl UndoStep {
    /// Ролик шага; правка схемы ролика не касается.
    pub fn roll_id(&self) -> Option<&str> {
        match self {
            UndoStep::Moved { roll_id, .. } => Some(roll_id),
            UndoStep::Taken(u) => Some(&u.roll_id),
            UndoStep::Territory(_) => None,
        }
    }

    /// Подпись шага для интерфейса: «перемещение Р-001», «забрал Р-003».
    pub fn label(&self) -> String {
        match self {
            UndoStep::Moved { roll_id, .. } => format!("перемещение {roll_id}"),
            UndoStep::Taken(u) => format!("забрал {}", u.roll_id),
            UndoStep::Territory(snap) => match (snap.edges.is_empty(), snap.containers.is_empty()) {
                (false, true) => "расстояния".to_string(),
                (true, false) => "отсеки и полки".to_string(),
                _ => "схема склада".to_string(),
            },
        }
    }
}

/// Стек отмен: последний шаг — сверху. Переполнение вытесняет самый старый шаг.
#[derive(Clone, Debug)]
pub struct UndoStack {
    limit: usize,
    steps: Vec<UndoStep>,
}

impl Default for UndoStack {
    fn default() -> Self {
        Self::new(Self::DEFAULT_LIMIT)
    }
}

impl UndoStack {
    pub const DEFAULT_LIMIT: usize = 20;

    pub fn new(limit: usize) -> Self {
        Self { limit: limit.max(1), steps: Vec::new() }
    }

    pub fn len(&self) -> usize {
        self.steps.len()
    }

    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    pub fn clear(&mut self) {
        self.steps.clear();
    }

    pub fn limit(&self) -> usize {
        self.limit
    }

    /// Подпись шага, который отменится следующим, — для кнопки «Отменить».
    pub fn top_label(&self) -> Option<String> {
        self.steps.last().map(UndoStep::label)
    }

    pub fn top_roll_id(&self) -> Option<&str> {
        self.steps.last().and_then(|s| s.roll_id())
    }

    /// Убирает самый новый шаг по ролику: действие отменили другим путём
    /// (например, кнопкой «Забрал»), и повторная отмена не должна его трогать.
    pub fn discard(&mut self, roll_id: &str) -> bool {
        match self.steps.iter().rposition(|s| s.roll_id() == Some(roll_id)) {
            Some(i) => {
                self.steps.remove(i);
                true
            }
            None => false,
        }
    }

    pub fn push(&mut self, step: UndoStep) {
        if self.steps.len() == self.limit {
            self.steps.remove(0);
        }
        self.steps.push(step);
    }

    /// Запоминает перемещение, сняв прежнее место и статус с самой доски.
    /// Звать сразу после успешного `Board::move_roll`.
    pub fn record_move(&mut self, board: &Board, roll_id: &str, from: Location, status: RollStatus) {
        debug_assert!(board.roll(roll_id).is_some(), "шаг записывается для существующего ролика");
        self.push(UndoStep::Moved { roll_id: roll_id.to_string(), from, status });
    }

    pub fn record_take(&mut self, undo: TakeUndo) {
        self.push(UndoStep::Taken(undo));
    }

    /// Запоминает правку схемы. `before` — снимок до правки. Возвращает false, если
    /// правка ничего не изменила: пустой шаг в стек не попадает.
    pub fn record_territory(&mut self, before: TerritorySnapshot, board: &Board) -> bool {
        let changed = before.changed_since(board);
        if changed.is_empty() {
            return false;
        }
        self.push(UndoStep::Territory(changed));
        true
    }

    /// Отменяет верхний шаг. Возвращает подпись отменённого шага, либо None, если
    /// отменять нечего или шаг уже неприменим (ролик удалён, статус разошёлся).
    pub fn undo(&mut self, board: &mut Board, now: i64) -> Option<String> {
        let step = self.steps.pop()?;
        let applied = match &step {
            UndoStep::Moved { roll_id, from, status } => {
                board.restore_roll_location(roll_id, from.clone(), *status, now)
            }
            UndoStep::Taken(u) => board.undo_take_roll(u, now),
            UndoStep::Territory(snap) => restore_territory(board, snap),
        };
        applied.then(|| step.label())
    }
}

/// Возврат расстояний и параметров отсеков/полок к снимку. Места не проверяются:
/// правка была допустимой, отмена возвращает прежнее состояние схемы как есть.
fn restore_territory(board: &mut Board, snap: &TerritorySnapshot) -> bool {
    let mut changed = false;
    for (id, distance) in &snap.edges {
        if let Some(e) = board.territory.edges.iter_mut().find(|e| &e.id == id) {
            e.distance_m = *distance;
            changed = true;
        }
    }
    for (id, bays, shelves) in &snap.containers {
        if let Some(c) = board.territory.containers.iter_mut().find(|c| &c.id == id) {
            c.sections = *bays;
            c.shelves = *shelves;
            changed = true;
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::demo_rolls;
    use crate::model::StorageKind;
    use crate::territory::seed_territory;

    const NOW: i64 = 1_700_000_000;

    fn fresh_board() -> Board {
        Board {
            rolls: demo_rolls(NOW),
            tasks: Vec::new(),
            history: Vec::new(),
            territory: seed_territory(),
            next_roll: 19,
            next_task: 1,
            next_history: 1,
        }
    }

    fn rack(container: &str, section: u32, level: u8) -> Location {
        Location {
            container: container.to_string(),
            storage: StorageKind::Rack,
            section,
            level,
            note: String::new(),
        }
    }

    fn pile(container: &str, note: &str) -> Location {
        Location {
            container: container.to_string(),
            storage: StorageKind::Pile,
            section: 0,
            level: 0,
            note: note.to_string(),
        }
    }

    #[test]
    fn undo_returns_roll_to_previous_place_and_status() {
        let mut board = fresh_board();
        let mut stack = UndoStack::default();
        let before = board.roll("Р-001").unwrap().clone();
        let to = pile("К09", "у окна");
        board.move_roll("Р-001", to.clone(), "", NOW).unwrap();
        stack.record_move(&board, "Р-001", before.location.clone(), before.status);
        assert_eq!(board.roll("Р-001").unwrap().location, to);
        assert_eq!(board.roll("Р-001").unwrap().status, RollStatus::Moved);

        assert_eq!(stack.undo(&mut board, NOW + 5).as_deref(), Some("перемещение Р-001"));
        let after = board.roll("Р-001").unwrap();
        assert_eq!(after.location, before.location);
        assert_eq!(after.status, before.status);
        assert_eq!(after.updated_at, NOW + 5);
        assert!(stack.is_empty());
        // Отмена попадает в историю ролика, а не молчит.
        assert!(board.history.iter().any(|h| h.action == "отмена перемещения"));
    }

    #[test]
    fn undo_take_restores_status_and_task_mark() {
        let mut board = fresh_board();
        let mut stack = UndoStack::default();
        let task = board.create_task("Сборка", &["Р-002".to_string()], NOW);
        let undo = board.take_roll("Р-002", NOW).unwrap();
        stack.record_take(undo);
        assert_eq!(board.roll("Р-002").unwrap().status, RollStatus::Issued);
        assert!(board.task(&task).unwrap().items[0].collected);

        assert_eq!(stack.undo(&mut board, NOW + 5).as_deref(), Some("забрал Р-002"));
        assert_eq!(board.roll("Р-002").unwrap().status, RollStatus::AtPlace);
        assert!(!board.task(&task).unwrap().items[0].collected);
    }

    #[test]
    fn several_steps_undo_in_reverse_order() {
        let mut board = fresh_board();
        let mut stack = UndoStack::default();
        let start = board.roll("Р-003").unwrap().location.clone();
        let first = rack("К10", 3, 1);
        let second = rack("К10", 7, 2);
        board.move_roll("Р-003", first.clone(), "", NOW).unwrap();
        stack.record_move(&board, "Р-003", start.clone(), RollStatus::AtPlace);
        board.move_roll("Р-003", second.clone(), "", NOW).unwrap();
        stack.record_move(&board, "Р-003", first.clone(), RollStatus::Moved);
        assert_eq!(stack.len(), 2);

        stack.undo(&mut board, NOW).unwrap();
        assert_eq!(board.roll("Р-003").unwrap().location, first);
        stack.undo(&mut board, NOW).unwrap();
        assert_eq!(board.roll("Р-003").unwrap().location, start);
        assert!(stack.undo(&mut board, NOW).is_none());
    }

    #[test]
    fn stack_keeps_only_limit_steps_and_drops_oldest() {
        let mut stack = UndoStack::new(3);
        let loc = pile("К01", "");
        for i in 0..5 {
            stack.push(UndoStep::Moved {
                roll_id: format!("Р-00{}", i + 1),
                from: loc.clone(),
                status: RollStatus::AtPlace,
            });
        }
        assert_eq!(stack.len(), 3);
        assert_eq!(stack.top_label().as_deref(), Some("перемещение Р-005"));
        assert_eq!(stack.limit(), 3);
    }

    #[test]
    fn step_for_deleted_roll_is_dropped_without_panic() {
        let mut board = fresh_board();
        let mut stack = UndoStack::default();
        let from = pile("К02", "");
        stack.record_move(&board, "Р-004", from, RollStatus::AtPlace);
        board.rolls.retain(|r| r.id != "Р-004");
        assert!(stack.undo(&mut board, NOW).is_none());
        assert!(stack.is_empty());
    }

    #[test]
    fn discard_removes_newest_step_of_that_roll_only() {
        let mut stack = UndoStack::default();
        let loc = pile("К01", "");
        for id in ["Р-001", "Р-002", "Р-001"] {
            stack.push(UndoStep::Moved { roll_id: id.to_string(), from: loc.clone(), status: RollStatus::AtPlace });
        }
        assert_eq!(stack.top_roll_id(), Some("Р-001"));
        assert!(stack.discard("Р-001"));
        assert_eq!(stack.len(), 2);
        assert_eq!(stack.top_roll_id(), Some("Р-002"));
        assert!(!stack.discard("Р-009"));
    }

    #[test]
    fn undo_restores_container_shelves_and_bays() {
        let mut board = fresh_board();
        let mut stack = UndoStack::default();
        let before = TerritorySnapshot::capture(&board);
        let old = board.territory.container("К01").unwrap().clone();
        board
            .set_container_params(&["К01".to_string()], Some(5), Some(4))
            .unwrap();
        assert_eq!(board.territory.container("К01").unwrap().sections, 5);
        assert!(stack.record_territory(before, &board));

        assert_eq!(stack.undo(&mut board, NOW).as_deref(), Some("отсеки и полки"));
        let c = board.territory.container("К01").unwrap();
        assert_eq!((c.sections, c.shelves), (old.sections, old.shelves));
    }

    #[test]
    fn undo_restores_warehouse_distance() {
        let mut board = fresh_board();
        let mut stack = UndoStack::default();
        let before = TerritorySnapshot::capture(&board);
        let was = board.territory.warehouse_distance_m("К05").unwrap();
        assert!(board.territory.set_warehouse_distance_m("К05", was + 15.0));
        assert!(stack.record_territory(before, &board));
        assert!((board.territory.warehouse_distance_m("К05").unwrap() - was).abs() > 1.0);

        assert_eq!(stack.undo(&mut board, NOW).as_deref(), Some("расстояния"));
        let back = board.territory.warehouse_distance_m("К05").unwrap();
        assert!((back - was).abs() < 0.05, "было {was}, стало {back}");
    }

    #[test]
    fn unchanged_territory_records_no_step() {
        let mut board = fresh_board();
        let mut stack = UndoStack::default();
        let before = TerritorySnapshot::capture(&board);
        assert!(!stack.record_territory(before, &board), "пустая правка не попадает в стек");
        assert!(stack.is_empty());
    }

    #[test]
    fn clear_empties_the_stack() {
        let mut stack = UndoStack::default();
        stack.push(UndoStep::Moved {
            roll_id: "Р-001".to_string(),
            from: pile("К01", ""),
            status: RollStatus::AtPlace,
        });
        stack.clear();
        assert!(stack.is_empty());
        assert!(stack.top_label().is_none());
    }
}
