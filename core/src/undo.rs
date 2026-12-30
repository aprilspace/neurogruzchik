//! История отмен: стек обратимых шагов пользователя (бэклог «Следующие задачи», п. 1).
//!
//! Шаг хранит только данные, нужные для возврата, — не копию доски. Память на шаг:
//! перемещение — `Location` (контейнер, тип места, секция, уровень, заметка) плюс два
//! поля, «Забрал» — идентификатор, статус и список заданий. При лимите 20 шагов это
//! единицы килобайт, поэтому ограничение по памяти не нужно, нужно ограничение по длине.

use crate::board::{Board, CollectedUndo, ContainerParamsUndo, EdgeDistanceUndo, TakeUndo};
use crate::model::{Location, RollStatus};

/// Обратимый шаг пользователя.
#[derive(Clone, Debug, PartialEq)]
pub enum UndoStep {
    /// Перемещение ролика: куда он шёл и с каким статусом был до шага.
    Moved { roll_id: String, from: Location, status: RollStatus },
    /// «Забрал»: возврат статуса и снятие отметки «собран» в заданиях.
    Taken(TakeUndo),
    /// Правка отсеков и полок контейнеров: прежние значения по каждому.
    ContainerParams(ContainerParamsUndo),
    /// Правка расстояний: «склад → контейнер» или лестница 1 → 2 этаж.
    EdgeDistance(EdgeDistanceUndo),
    /// Отметка «собран» в задании: снимается, статус ролика остаётся как есть.
    Collected(CollectedUndo),
}

impl UndoStep {
    /// Ролик шага, если шаг про ролик. Правки схемы ролика не касаются.
    pub fn roll_id(&self) -> Option<&str> {
        match self {
            UndoStep::Moved { roll_id, .. } => Some(roll_id),
            UndoStep::Taken(u) => Some(&u.roll_id),
            UndoStep::ContainerParams(_) | UndoStep::EdgeDistance(_) | UndoStep::Collected(_) => {
                None
            }
        }
    }

    /// Подпись шага для интерфейса: «перемещение Р-001», «забрал Р-003»,
    /// «отсеки К01–К08», «расстояние К05», «лестница 1 → 2 этаж».
    pub fn label(&self) -> String {
        match self {
            UndoStep::Moved { roll_id, .. } => format!("перемещение {roll_id}"),
            UndoStep::Taken(u) => format!("забрал {}", u.roll_id),
            UndoStep::ContainerParams(u) => match u.prev.as_slice() {
                [(id, _, _)] => format!("отсеки {id}"),
                many => format!("отсеки {} контейнеров", many.len()),
            },
            UndoStep::EdgeDistance(u) => u.label.clone(),
            UndoStep::Collected(u) => format!("собран {}", u.roll_id),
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
        self.steps.last().and_then(UndoStep::roll_id)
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

    pub fn record_container_params(&mut self, undo: ContainerParamsUndo) {
        self.push(UndoStep::ContainerParams(undo));
    }

    pub fn record_edge_distance(&mut self, undo: EdgeDistanceUndo) {
        self.push(UndoStep::EdgeDistance(undo));
    }

    pub fn record_collected(&mut self, undo: CollectedUndo) {
        self.push(UndoStep::Collected(undo));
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
            UndoStep::ContainerParams(u) => board.undo_container_params(u),
            UndoStep::EdgeDistance(u) => board.undo_edge_distances(u),
            UndoStep::Collected(u) => board.undo_collected(u, now),
        };
        applied.then(|| step.label())
    }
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
    fn undo_container_params_returns_bays_and_shelves() {
        let mut board = fresh_board();
        let mut stack = UndoStack::default();
        let ids = vec!["К01".to_string(), "К02".to_string()];
        let (bays_before, shelves_before) = {
            let c = board.territory.container("К01").unwrap();
            (c.sections, c.shelves)
        };
        let (_, undo) = board
            .set_container_params_undoable(&ids, Some(4), Some(5))
            .unwrap();
        stack.record_container_params(undo.expect("правка изменила параметры"));
        assert_eq!(board.territory.container("К01").unwrap().sections, 4);
        assert_eq!(board.territory.container("К02").unwrap().shelves, 5);

        assert_eq!(stack.undo(&mut board, NOW).as_deref(), Some("отсеки 2 контейнеров"));
        let c = board.territory.container("К01").unwrap();
        assert_eq!((c.sections, c.shelves), (bays_before, shelves_before));
        assert!(stack.is_empty());
    }

    #[test]
    fn undo_container_params_is_none_when_nothing_changed() {
        let mut board = fresh_board();
        let c = board.territory.container("К03").unwrap().clone();
        let (_, undo) = board
            .set_container_params_undoable(&["К03".to_string()], Some(c.sections), Some(c.shelves))
            .unwrap();
        assert!(undo.is_none(), "шаг без изменений не попадает в стек");
    }

    #[test]
    fn undo_warehouse_distance_restores_edges() {
        let mut board = fresh_board();
        let mut stack = UndoStack::default();
        let before = board.territory.warehouse_distance_m("К05").unwrap();
        let undo = board
            .set_warehouse_distance_undoable("К05", before + 20.0)
            .expect("расстояние изменилось");
        assert!(!undo.prev.is_empty());
        stack.record_edge_distance(undo);
        let moved = board.territory.warehouse_distance_m("К05").unwrap();
        assert!((moved - (before + 20.0)).abs() < 0.2, "стало {moved}");

        let label = stack.undo(&mut board, NOW).expect("шаг применим");
        assert!(label.starts_with("расстояние "), "подпись: {label}");
        let back = board.territory.warehouse_distance_m("К05").unwrap();
        assert!((back - before).abs() < 0.2, "вернулось {back}, ждали {before}");
    }

    #[test]
    fn undo_stairs_restores_stairs_length() {
        let mut board = fresh_board();
        let mut stack = UndoStack::default();
        let before = board.territory.stairs_m().unwrap();
        let undo = board
            .set_stairs_undoable(before + 3.0)
            .expect("лестница изменилась");
        stack.record_edge_distance(undo);
        assert!((board.territory.stairs_m().unwrap() - (before + 3.0)).abs() < 0.2);

        assert_eq!(
            stack.undo(&mut board, NOW).as_deref(),
            Some("лестница 1 → 2 этаж")
        );
        assert!((board.territory.stairs_m().unwrap() - before).abs() < 1e-9);
    }

    #[test]
    fn territory_steps_have_no_roll_id_and_survive_discard() {
        let mut stack = UndoStack::default();
        stack.record_container_params(ContainerParamsUndo {
            prev: vec![("К01".to_string(), 2, 3)],
        });
        stack.push(UndoStep::Moved {
            roll_id: "Р-001".to_string(),
            from: pile("К01", ""),
            status: RollStatus::AtPlace,
        });
        assert_eq!(stack.top_label().as_deref(), Some("перемещение Р-001"));
        assert!(stack.discard("Р-001"));
        assert_eq!(stack.top_label().as_deref(), Some("отсеки К01"));
        assert_eq!(stack.top_roll_id(), None, "у правки схемы ролика нет");
    }

    #[test]
    fn undo_collected_removes_mark_but_keeps_status() {
        let mut board = fresh_board();
        let mut stack = UndoStack::default();
        let task = board.create_task("Сборка", &["Р-002".to_string()], NOW);
        assert!(board.mark_collected(&task, "Р-002", true, NOW));
        let status_after_mark = board.roll("Р-002").unwrap().status;
        stack.record_collected(CollectedUndo {
            task_id: task.clone(),
            roll_id: "Р-002".to_string(),
        });

        assert_eq!(stack.undo(&mut board, NOW + 5).as_deref(), Some("собран Р-002"));
        assert!(!board.task(&task).unwrap().items[0].collected, "отметка снята");
        assert_eq!(
            board.roll("Р-002").unwrap().status,
            status_after_mark,
            "статус ролика не меняется"
        );
        assert!(board.history.iter().any(|h| h.action == "отмена отметки сборки"));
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
