//! Интеграционный тест «как в приложении»: сценарий кладовщика от первого запуска
//! до маршрута, выдачи, перезапуска с SQLite и редактора расстояний.
//!
//! Повторяет последовательность вызовов, которую делает контроллер `app/src/lib.rs`.

use neurocore::model::*;
use neurocore::{Board, Storage};

fn rack(container: &str, section: u32, level: u8) -> Location {
    Location {
        container: container.to_string(),
        storage: StorageKind::Rack,
        section,
        level,
        note: String::new(),
    }
}

fn temp_db(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("neurogruzchik_it_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(format!("{}.sqlite", name));
    let _ = std::fs::remove_file(&p);
    p
}

fn roll(id: &str, name: &str, loc: Location) -> Roll {
    Roll {
        id: id.to_string(),
        name: name.to_string(),
        color: "белый".to_string(),
        batch: "П-001".to_string(),
        length_m: 25.0,
        weight_kg: 0.0,
        location: loc,
        notes: String::new(),
        status: RollStatus::AtPlace,
        created_at: 0,
        updated_at: 0,
    }
}

#[test]
fn full_worker_flow_through_app_api_and_sqlite() {
    let db = temp_db("flow");
    let mut storage = Storage::open(&db).expect("open sqlite");
    let mut board: Board = storage.load_board();
    let t = 1_000_000i64;

    // Первый запуск: примерная схема и демо-ролики из ядра.
    assert_eq!(board.territory.containers.len(), 10);
    assert!(!board.rolls.is_empty());

    // 1. Добавление ролика из карточки (валидация места — как в UI).
    let loc_a = rack("К03", 2, 2);
    assert!(neurocore::validate_location(&board.territory, &loc_a).is_ok());
    let id_a = board.add_roll(roll("", "Лён белый", loc_a.clone()), t);
    assert!(id_a.starts_with("Р-"));
    assert_eq!(board.roll(&id_a).unwrap().location, loc_a);

    // 2. Перемещение ролика в верхний контейнер (через лестницу).
    let loc_b = rack("К06", 4, 1);
    board.move_roll(&id_a, loc_b.clone(), "переставили", t + 10).expect("move");
    assert_eq!(board.roll(&id_a).unwrap().location, loc_b);
    assert!(board.history.iter().any(|h| h.roll_id == id_a && h.to.is_some()));

    // 3. Второй ролик — в маленький контейнер (куча, без секций).
    let loc_pile = Location {
        container: "К09".to_string(),
        storage: StorageKind::Pile,
        section: 0,
        level: 0,
        note: "у входа слева".to_string(),
    };
    assert!(neurocore::validate_location(&board.territory, &loc_pile).is_ok());
    let id_b = board.add_roll(roll("", "Хлопок синий", loc_pile), t + 20);
    assert_ne!(id_a, id_b);
    // Некорректное место (стеллаж в маленьком контейнере) отклоняется.
    assert!(neurocore::validate_location(&board.territory, &rack("К09", 1, 1)).is_err());

    // 4. Задание из отмеченных роликов.
    let task_id = board.create_task("Сборка на утро", &[id_a.clone(), id_b.clone()], t + 30);
    assert_eq!(board.task(&task_id).unwrap().items.len(), 2);
    assert_eq!(board.active_tasks().len(), 1);

    // 5. Маршрут по заданию: посещает оба контейнера, возвращается на склад.
    let route = board.route_for_task(&task_id).expect("route");
    assert_eq!(route.stops.len(), 2);
    assert!(route.total_m > 0.0 && route.return_m > 0.0);
    let visited: Vec<&str> = route.stops.iter().map(|s| s.container_id.as_str()).collect();
    assert!(visited.contains(&"К06"));
    assert!(visited.contains(&"К09"));
    // Верхний контейнер требует лестницу (подъём или спуск на пути).
    assert!(route.climbs + route.descents + route.return_climbs + route.return_descents > 0);

    // 6. Отметка «собран» + завершение задания → ролики выданы.
    assert!(board.mark_collected(&task_id, &id_a, true, t + 40));
    assert_eq!(board.task(&task_id).unwrap().collected_count(), 1);
    assert!(board.finish_task(&task_id, t + 50));
    assert_eq!(board.task(&task_id).unwrap().status, TaskStatus::Done);
    assert_eq!(board.roll(&id_a).unwrap().status, RollStatus::Issued);
    assert_eq!(board.roll(&id_b).unwrap().status, RollStatus::AtPlace);

    // 7. Сохранение в SQLite и «перезапуск приложения».
    storage.save_board(&board).expect("save");
    drop(storage);
    let mut storage2 = Storage::open(&db).expect("reopen");
    let board2 = storage2.load_board();
    assert_eq!(board2.rolls.len(), board.rolls.len());
    assert_eq!(board2.tasks.len(), 1);
    assert_eq!(board2.roll(&id_a).unwrap().status, RollStatus::Issued);
    assert_eq!(board2.roll(&id_a).unwrap().location, loc_b);
    assert!(board2.history.len() >= board.history.len());

    // 8. Редактор расстояний: меняем пролёт и закрываем проход.
    let mut board3 = board2.clone();
    let e = board3.territory.edges.iter_mut().find(|e| e.id == "e2").unwrap();
    e.distance_m = 777.0;
    let base = board3.route_for_rolls(&[id_a.clone(), id_b.clone()]);
    let closed = board3.territory.edges.iter_mut().find(|e| e.id == "e2").unwrap();
    closed.closed = true;
    let rerouted = board3.route_for_rolls(&[id_a.clone(), id_b.clone()]);
    // Закрытие e2 (К01) не ломает маршрут: обход остаётся.
    assert_eq!(rerouted.stops.len(), 2);
    assert!(rerouted.outside_m > 0.0 && base.outside_m > 0.0);

    // 9. Экспорт/импорт JSON — как кнопки в разделе «Ещё».
    let json = board3.export_json();
    let imported = Board::import_json(&json).expect("import");
    assert_eq!(imported.rolls.len(), board3.rolls.len());
    assert_eq!(imported.tasks.len(), board3.tasks.len());
    assert_eq!(imported.territory.edges.len(), board3.territory.edges.len());

    // 10. Настройки скорости влияют только на время, не на длину.
    let mut board4 = board3.clone();
    board4.territory.settings.walk_speed_m_per_min = 30.0;
    let slow = board4.route_for_rolls(&[id_a.clone(), id_b.clone()]);
    assert!((slow.total_m - rerouted.total_m).abs() < 1e-6);
    assert!(slow.minutes >= rerouted.minutes);
}
