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
        node("E1", "Вход К01 (низ)", NodeKind::Entrance, 30.0, 110.0),
        node("E2", "Вход К02 (низ)", NodeKind::Entrance, 70.0, 110.0),
        node("E3", "Вход К03 (низ)", NodeKind::Entrance, 30.0, 70.0),
        node("E4", "Вход К04 (низ)", NodeKind::Entrance, 70.0, 70.0),
        node("E5", "Вход К05 (верх)", NodeKind::Entrance, 30.0, 110.0),
        node("E6", "Вход К06 (верх)", NodeKind::Entrance, 70.0, 110.0),
        node("E7", "Вход К07 (верх)", NodeKind::Entrance, 30.0, 70.0),
        node("E8", "Вход К08 (верх)", NodeKind::Entrance, 70.0, 70.0),
        node("E9", "Вход К09 (маленький)", NodeKind::Entrance, 50.0, 40.0),
        node("E10", "Вход К10 (отдельный)", NodeKind::Entrance, 150.0, 20.0),
        node("SB", "Лестница — низ", NodeKind::StairsBottom, 12.0, 90.0),
        node("ST", "Лестница — верх", NodeKind::StairsTop, 12.0, 90.0),
        node("J1", "Развилка у главной группы", NodeKind::Junction, 50.0, 110.0),
        node("J2", "Поворот к маленькому контейнеру", NodeKind::Junction, 50.0, 65.0),
    ];

    let edges = vec![
        // Земля: здание -> развилка -> входы нижних контейнеров.
        edge("e1", "W", "J1", 45.0, "Здание — главная развилка"),
        edge("e21", "W", "J2", 60.0, "Здание — боковая дорожка"),
        edge("e2", "J1", "E1", 20.0, "К К01"),
        edge("e3", "J1", "E2", 20.0, "К К02"),
        edge("e4", "E1", "E3", 40.0, "Вдоль нижнего ряда"),
        edge("e5", "E2", "E4", 40.0, "Вдоль нижнего ряда"),
        edge("e6", "E3", "E4", 40.0, "Торцевой проход"),
        edge("e7", "J1", "J2", 45.0, "К маленькому контейнеру"),
        edge("e8", "J2", "E9", 25.0, "К К09"),
        edge("e9", "J2", "E4", 22.0, "От развилки к К04"),
        // Лестница: низ соединён с землёй у здания, верх — с входами верхних контейнеров.
        edge("e10", "W", "SB", 25.0, "Здание — лестница (низ)"),
        edge("e11", "SB", "ST", 6.0, "Подъём по лестнице"),
        edge("e12", "ST", "E5", 20.0, "Верх — К05"),
        edge("e13", "ST", "E7", 20.0, "Верх — К07"),
        edge("e14", "E5", "E6", 40.0, "Верхний ряд"),
        edge("e15", "E7", "E8", 40.0, "Верхний ряд"),
        edge("e16", "E6", "E8", 40.0, "Верхний торцевой проход"),
        edge("e17", "E5", "E7", 40.0, "Верхний ряд (бок)"),
        // Отдельный контейнер.
        edge("e19", "J2", "E10", 110.0, "Дальняя дорожка"),
        edge("e20", "E10", "E9", 95.0, "Обратная дорожка"),
    ];

    let containers = vec![
        regular("К01", "Контейнер К01 (низ)", 1, "E1", 10, 20.0, 100.0),
        regular("К02", "Контейнер К02 (низ)", 1, "E2", 10, 80.0, 100.0),
        regular("К03", "Контейнер К03 (низ)", 1, "E3", 10, 20.0, 60.0),
        regular("К04", "Контейнер К04 (низ)", 1, "E4", 10, 80.0, 60.0),
        regular("К05", "Контейнер К05 (верх)", 2, "E5", 10, 20.0, 100.0),
        regular("К06", "Контейнер К06 (верх)", 2, "E6", 10, 80.0, 100.0),
        regular("К07", "Контейнер К07 (верх)", 2, "E7", 10, 20.0, 60.0),
        regular("К08", "Контейнер К08 (верх)", 2, "E8", 10, 80.0, 60.0),
        Container {
            id: "К09".to_string(),
            name: "Маленький контейнер К09".to_string(),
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
            note: "Стеллажей нет: рулоны лежат общей кучей на полу".to_string(),
        },
        Container {
            id: "К10".to_string(),
            name: "Отдельный контейнер К10".to_string(),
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
