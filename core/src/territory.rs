//! Примерная схема территории склада.
//!
//! ВАЖНО: координаты и расстояния — условные, для наглядности, не соответствуют реальному
//! масштабу. Пользователь редактирует расстояния рёбер и расположение объектов в редакторе карты.
//!
//! Состав схемы: здание склада, 4 нижних обычных контейнера, 4 верхних контейнера над ними,
//! лестница к верхнему уровню, 1 маленький контейнер за основной группой, 1 отдельный контейнер
//! в отдалении. Итого 10 контейнеров.

use crate::model::*;

fn node(id: &str, label: &str, kind: NodeKind, x: f64, y: f64) -> MapNode {
    MapNode {
        id: id.to_string(),
        label: label.to_string(),
        kind,
        x,
        y,
    }
}

fn edge(id: &str, a: &str, b: &str, d: f64, label: &str) -> MapEdge {
    MapEdge {
        id: id.to_string(),
        a: a.to_string(),
        b: b.to_string(),
        distance_m: d,
        closed: false,
        label: label.to_string(),
    }
}

fn regular(id: &str, name: &str, level: u8, entrance: &str, sections: u32, x: f64, y: f64) -> Container {
    Container {
        id: id.to_string(),
        name: name.to_string(),
        kind: ContainerKind::Regular,
        level,
        entrance_node: entrance.to_string(),
        sections,
        first_section_m: 1.0,
        section_step_m: 1.5,
        x,
        y,
        w: 36.0,
        h: 20.0,
        note: String::new(),
    }
}

/// Примерная схема. Масштаб и расстояния УСЛОВНЫ — их нужно настроить под реальную площадку.
pub fn seed_territory() -> Territory {
    // Верхние контейнеры К05..К08 стоят над нижними К01..К04 (та же площадка, уровень 2).
    // Входы верхних контейнеров доступны только по лестнице: узел ST (верх лестницы)
    // соединяет входы верхних контейнеров; нижние входы и здание — на земле.
    let nodes = vec![
        node("W", "Здание склада", NodeKind::Warehouse, 50.0, 150.0),
        node("E1", "Вход 1-й (низ)", NodeKind::Entrance, 30.0, 110.0),
        node("E2", "Вход 2-й (низ)", NodeKind::Entrance, 70.0, 110.0),
        node("E3", "Вход 3-й (низ)", NodeKind::Entrance, 30.0, 70.0),
        node("E4", "Вход 4-й (низ)", NodeKind::Entrance, 70.0, 70.0),
        node("E5", "Вход 5-й (верх)", NodeKind::Entrance, 30.0, 110.0),
        node("E6", "Вход 6-й (верх)", NodeKind::Entrance, 70.0, 110.0),
        node("E7", "Вход 7-й (верх)", NodeKind::Entrance, 30.0, 70.0),
        node("E8", "Вход 8-й (верх)", NodeKind::Entrance, 70.0, 70.0),
        node("E9", "Вход в Микро-Чашкин", NodeKind::Entrance, 50.0, 40.0),
        node("E10", "Вход в Чашкин", NodeKind::Entrance, 150.0, 20.0),
        node("SB", "Лестница — низ", NodeKind::StairsBottom, 12.0, 90.0),
        node("ST", "Лестница — верх", NodeKind::StairsTop, 12.0, 90.0),
        node("J1", "Развилка у главной группы", NodeKind::Junction, 50.0, 110.0),
        node("J2", "Поворот к маленькому контейнеру", NodeKind::Junction, 50.0, 65.0),
    ];

    let edges = vec![
        // Земля: здание -> развилка -> входы нижних контейнеров.
        edge("e1", "W", "J1", 45.0, "Здание — главная развилка"),
        edge("e21", "W", "J2", 60.0, "Здание — боковая дорожка"),
        edge("e2", "J1", "E1", 20.0, "К 1-й"),
        edge("e3", "J1", "E2", 20.0, "К 2-й"),
        edge("e4", "E1", "E3", 40.0, "Вдоль нижнего ряда"),
        edge("e5", "E2", "E4", 40.0, "Вдоль нижнего ряда"),
        edge("e6", "E3", "E4", 40.0, "Торцевой проход"),
        edge("e7", "J1", "J2", 45.0, "К маленькому контейнеру"),
        edge("e8", "J2", "E9", 25.0, "К Микро-Чашкину"),
        edge("e9", "J2", "E4", 22.0, "От развилки к 4-й"),
        // Лестница: низ соединён с землёй у здания, верх — с входами верхних контейнеров.
        edge("e10", "W", "SB", 25.0, "Здание — лестница (низ)"),
        edge("e11", "SB", "ST", 6.0, "Подъём по лестнице"),
        edge("e12", "ST", "E5", 20.0, "Верх — 5-й"),
        edge("e13", "ST", "E7", 20.0, "Верх — 7-й"),
        edge("e14", "E5", "E6", 40.0, "Верхний ряд"),
        edge("e15", "E7", "E8", 40.0, "Верхний ряд"),
        edge("e16", "E6", "E8", 40.0, "Верхний торцевой проход"),
        edge("e17", "E5", "E7", 40.0, "Верхний ряд (бок)"),
        // Отдельный контейнер.
        edge("e19", "J2", "E10", 110.0, "Дальняя дорожка"),
        edge("e20", "E10", "E9", 95.0, "Обратная дорожка"),
    ];

    let containers = vec![
        regular("К01", "1-й", 1, "E1", 10, 20.0, 100.0),
        regular("К02", "2-й", 1, "E2", 10, 80.0, 100.0),
        regular("К03", "3-й", 1, "E3", 10, 20.0, 60.0),
        regular("К04", "4-й", 1, "E4", 10, 80.0, 60.0),
        regular("К05", "5-й", 2, "E5", 10, 20.0, 100.0),
        regular("К06", "6-й", 2, "E6", 10, 80.0, 100.0),
        regular("К07", "7-й", 2, "E7", 10, 20.0, 60.0),
        regular("К08", "8-й", 2, "E8", 10, 80.0, 60.0),
        Container {
            id: "К09".to_string(),
            name: "Микро-Чашкин".to_string(),
            kind: ContainerKind::Small,
            level: 1,
            entrance_node: "E9".to_string(),
            sections: 0,
            first_section_m: 0.0,
            section_step_m: 0.0,
            x: 40.0,
            y: 25.0,
            w: 26.0,
            h: 16.0,
            note: "Стеллажей нет: ролики лежат общей кучей на полу".to_string(),
        },
        Container {
            id: "К10".to_string(),
            name: "Чашкин".to_string(),
            kind: ContainerKind::Detached,
            level: 1,
            entrance_node: "E10".to_string(),
            sections: 10,
            first_section_m: 1.0,
            section_step_m: 1.5,
            x: 145.0,
            y: 8.0,
            w: 36.0,
            h: 20.0,
            note: "Стоит отдельно, в отдалении от основной группы".to_string(),
        },
    ];

    Territory {
        nodes,
        edges,
        containers,
        settings: Settings::default(),
        approx: true,
        note: "Примерная схема. Расстояния и расположение объектов УСЛОВНЫ и не соответствуют \
               реальному масштабу — настройте их в редакторе карты."
            .to_string(),
    }
}

/// Стандартные названия контейнеров: 1-4 (первый этаж), 5-8 (второй этаж),
/// 9 - Микро-Чашкин (маленький, куча), 10 - Чашкин (отдельный).
pub const CONTAINER_NAME_BY_ID: [(&str, &str); 10] = [
    ("К01", "1-й"),
    ("К02", "2-й"),
    ("К03", "3-й"),
    ("К04", "4-й"),
    ("К05", "5-й"),
    ("К06", "6-й"),
    ("К07", "7-й"),
    ("К08", "8-й"),
    ("К09", "Микро-Чашкин"),
    ("К10", "Чашкин"),
];

/// Приводит сохранённую (старую) схему к актуальным названиям контейнеров и узлов.
/// Возвращает true, если что-то изменилось.
pub fn migrate_legacy_names(t: &mut Territory) -> bool {
    let mut changed = false;
    for c in t.containers.iter_mut() {
        if let Some((_, new_name)) = CONTAINER_NAME_BY_ID.iter().find(|(id, _)| *id == c.id) {
            if c.name != *new_name {
                c.name = (*new_name).to_string();
                changed = true;
            }
        }
        if c.note.contains("ролик") {
            c.note = c.note.replace("ролики", "ролики").replace("роликов", "роликов");
            changed = true;
        }
    }
    for n in t.nodes.iter_mut() {
        for (id, name) in CONTAINER_NAME_BY_ID.iter() {
            if n.label.contains(id) {
                n.label = n.label.replace(id, name);
                changed = true;
            }
        }
    }
    for e in t.edges.iter_mut() {
        for (id, name) in CONTAINER_NAME_BY_ID.iter() {
            if e.label.contains(id) {
                e.label = e.label.replace(id, name);
                changed = true;
            }
        }
    }
    changed
}
