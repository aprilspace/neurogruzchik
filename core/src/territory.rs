//! Схема территории склада.
//!
//! Схема по умолчанию повторяет реальную площадку: четыре нижних контейнера (1-й — 4-й)
//! стоят вплотную в один ряд, над ними на втором этаже — контейнеры 5-й — 8-й.
//! Контейнеры развёрнуты так, что узкий торец с входом обращён к складу, а вытянутая
//! сторона уходит от склада. Более далёкие объекты (Микро-Чашкин, Чашкин) — за рядом
//! и в отдалении.
//!
//! Расстояния в рёбрах — условные метры: их настраивает пользователь
//! (экран «Расстояния» или расширенный редактор проходов).

use crate::model::*;

/// Версия схемы по умолчанию. Поднимается при изменении стандартной геометрии —
/// по ней `storage::load_board` решает, нужна ли миграция сохранённой территории.
pub const SCHEMA_VERSION: u32 = 2;

/// Расстояния рёбер в схеме v0.5.0 — эталон «пользователь ничего не менял».
const LEGACY_EDGES: [(&str, f64); 20] = [
    ("e1", 45.0),
    ("e2", 20.0),
    ("e3", 20.0),
    ("e4", 40.0),
    ("e5", 40.0),
    ("e6", 40.0),
    ("e7", 45.0),
    ("e8", 25.0),
    ("e9", 22.0),
    ("e10", 25.0),
    ("e11", 6.0),
    ("e12", 20.0),
    ("e13", 20.0),
    ("e14", 40.0),
    ("e15", 40.0),
    ("e16", 40.0),
    ("e17", 40.0),
    ("e19", 110.0),
    ("e20", 95.0),
    ("e21", 60.0),
];

/// Размеры контейнера: узкий торец (вход) к складу, вытянутая сторона от склада.
const BOX_W: f64 = 20.0;
const BOX_H: f64 = 36.0;
/// Верхняя граница ряда нижних контейнеров; входы — на нижней грани (ближе к складу).
const ROW_TOP: f64 = 70.0;
const ROW_STEP: f64 = 20.0;
const ROW_LEFT: f64 = 20.0;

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

fn regular(id: &str, name: &str, level: u8, entrance: &str, sections: u32, x: f64) -> Container {
    Container {
        id: id.to_string(),
        name: name.to_string(),
        kind: ContainerKind::Regular,
        level,
        entrance_node: entrance.to_string(),
        sections,
        shelves: 3,
        first_section_m: 1.0,
        section_step_m: 1.5,
        x,
        y: ROW_TOP,
        w: BOX_W,
        h: BOX_H,
        note: String::new(),
    }
}

/// Координата входа по умолчанию: центр нижней (обращённой к складу) грани.
fn entrance_x(x: f64) -> f64 {
    x + BOX_W / 2.0
}

fn entrance_y() -> f64 {
    ROW_TOP + BOX_H
}

/// Схема по умолчанию: ряд 1–4 вплотную, 5–8 над ними, входы к складу.
pub fn seed_territory() -> Territory {
    let row_y = entrance_y();
    let x1 = ROW_LEFT;
    let x2 = ROW_LEFT + ROW_STEP;
    let x3 = ROW_LEFT + 2.0 * ROW_STEP;
    let x4 = ROW_LEFT + 3.0 * ROW_STEP;
    let right_end = x4 + BOX_W;

    let nodes = vec![
        node("W", "Здание склада", NodeKind::Warehouse, 60.0, 165.0),
        node("J1", "Развилка перед рядом", NodeKind::Junction, 60.0, 130.0),
        // Входы нижних контейнеров — на нижней грани, обращённой к складу.
        node("E1", "Вход 1-го (низ)", NodeKind::Entrance, entrance_x(x1), row_y),
        node("E2", "Вход 2-го (низ)", NodeKind::Entrance, entrance_x(x2), row_y),
        node("E3", "Вход 3-го (низ)", NodeKind::Entrance, entrance_x(x3), row_y),
        node("E4", "Вход 4-го (низ)", NodeKind::Entrance, entrance_x(x4), row_y),
        // Входы верхних контейнеров — там же, но доступны только по лестнице.
        node("E5", "Вход 5-го (верх)", NodeKind::Entrance, entrance_x(x1), row_y),
        node("E6", "Вход 6-го (верх)", NodeKind::Entrance, entrance_x(x2), row_y),
        node("E7", "Вход 7-го (верх)", NodeKind::Entrance, entrance_x(x3), row_y),
        node("E8", "Вход 8-го (верх)", NodeKind::Entrance, entrance_x(x4), row_y),
        node("E9", "Вход в Микро-Чашкин", NodeKind::Entrance, 60.0, 34.0),
        node("E10", "Вход в Чашкин", NodeKind::Entrance, 182.0, 34.0),
        // Проходы вокруг ряда: между контейнерами проходов нет, обход только по торцам.
        node("JL", "Обход слева (перед рядом)", NodeKind::Junction, ROW_LEFT - 10.0, 130.0),
        node("JLU", "Левый торец ряда", NodeKind::Junction, ROW_LEFT - 10.0, 50.0),
        node("JR", "Обход справа (перед рядом)", NodeKind::Junction, right_end + 10.0, 130.0),
        node("JRU", "Правый торец ряда", NodeKind::Junction, right_end + 10.0, 50.0),
        node("JB", "Задний проход", NodeKind::Junction, 60.0, 50.0),
        node("J2", "Поворот к Чашкину", NodeKind::Junction, right_end + 30.0, 50.0),
        node("SB", "Лестница — низ", NodeKind::StairsBottom, ROW_LEFT - 10.0, 145.0),
        node("ST", "Лестница — верх", NodeKind::StairsTop, ROW_LEFT - 10.0, 145.0),
    ];

    let edges = vec![
        // Земля: склад -> развилка -> входы нижнего ряда (ряд вплотную).
        edge("e1", "W", "J1", 45.0, "Здание — развилка перед рядом"),
        edge("e2", "J1", "E1", 22.0, "К 1-му"),
        edge("e3", "E1", "E2", 2.0, "Вдоль ряда: 1–2"),
        edge("e4", "E2", "E3", 2.0, "Вдоль ряда: 2–3"),
        edge("e5", "E3", "E4", 2.0, "Вдоль ряда: 3–4"),
        // Обход ряда по торцам (между контейнерами проходов нет).
        edge("e6", "J1", "JL", 26.0, "Обход слева"),
        edge("e7", "JL", "JLU", 40.0, "Левый торец ряда"),
        edge("e20", "JLU", "JB", 45.0, "Задний проход (слева)"),
        edge("e8", "JB", "E9", 12.0, "К Микро-Чашкину"),
        edge("e9", "J1", "JR", 26.0, "Обход справа"),
        edge("e10", "JR", "JRU", 40.0, "Правый торец ряда"),
        edge("e21", "JRU", "J2", 20.0, "За рядом справа"),
        edge("e11", "J2", "E10", 65.0, "К Чашкину"),
        edge("e12", "J2", "JB", 40.0, "Задний проход (справа)"),
        // Лестница на второй этаж.
        edge("e19", "W", "JR", 58.0, "Здание — правый обход"),
        edge("e13", "W", "SB", 28.0, "Здание — лестница (низ)"),
        edge("e14", "SB", "ST", 6.0, "Лестница 1 → 2 этаж"),
        // Верхний этаж: от верха лестницы к входам верхних контейнеров.
        edge("e15", "ST", "E5", 24.0, "Верх — к 5-му"),
        edge("e16", "E5", "E6", 2.0, "Верхний ряд: 5–6"),
        edge("e17", "E6", "E7", 2.0, "Верхний ряд: 6–7"),
        edge("e18", "E7", "E8", 2.0, "Верхний ряд: 7–8"),
    ];

    let containers = vec![
        regular("К01", "1-й", 1, "E1", 10, x1),
        regular("К02", "2-й", 1, "E2", 10, x2),
        regular("К03", "3-й", 1, "E3", 10, x3),
        regular("К04", "4-й", 1, "E4", 10, x4),
        regular("К05", "5-й", 2, "E5", 10, x1),
        regular("К06", "6-й", 2, "E6", 10, x2),
        regular("К07", "7-й", 2, "E7", 10, x3),
        regular("К08", "8-й", 2, "E8", 10, x4),
        Container {
            id: "К09".to_string(),
            name: "Микро-Чашкин".to_string(),
            kind: ContainerKind::Small,
            level: 1,
            entrance_node: "E9".to_string(),
            sections: 0,
            shelves: 1,
            first_section_m: 0.0,
            section_step_m: 0.0,
            x: 47.0,
            y: 16.0,
            w: 26.0,
            h: 18.0,
            note: "Стеллажей нет: ролики лежат общей кучей на полу".to_string(),
        },
        Container {
            id: "К10".to_string(),
            name: "Чашкин".to_string(),
            kind: ContainerKind::Detached,
            level: 1,
            entrance_node: "E10".to_string(),
            sections: 10,
            shelves: 3,
            first_section_m: 1.0,
            section_step_m: 1.5,
            x: 164.0,
            y: 14.0,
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
        note: "Схема по умолчанию: контейнеры 1–4 вплотную в ряд, 5–8 над ними на втором \
               этаже, входы обращены к складу. Расстояния УСЛОВНЫ — задайте реальные \
               в разделе «Расстояния»."
            .to_string(),
        schema_version: SCHEMA_VERSION,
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

impl Territory {
    fn node_mut(&mut self, id: &str) -> Option<&mut MapNode> {
        self.nodes.iter_mut().find(|n| n.id == id)
    }

    /// Ставит узел входа контейнера на середину грани, ближайшей к складу:
    /// вход всегда обращён к складу, даже если контейнер перетащили.
    pub fn sync_entrance(&mut self, id: &str) -> bool {
        let (entrance_id, x, y, w, h) = match self.container(id) {
            Some(c) if !c.entrance_node.is_empty() => (c.entrance_node.clone(), c.x, c.y, c.w, c.h),
            _ => return false,
        };
        let (wx, wy) = match self.warehouse_node() {
            Some(w) => (w.x, w.y),
            None => (x + w / 2.0, y + h + 1.0),
        };
        let cx = x + w / 2.0;
        let cy = y + h / 2.0;
        let dx = wx - cx;
        let dy = wy - cy;
        let (nx, ny) = if dy.abs() >= dx.abs() {
            if dy >= 0.0 {
                (cx, y + h)
            } else {
                (cx, y)
            }
        } else if dx >= 0.0 {
            (x + w, cy)
        } else {
            (x, cy)
        };
        match self.node_mut(&entrance_id) {
            Some(n) if (n.x - nx).abs() > 1e-9 || (n.y - ny).abs() > 1e-9 => {
                n.x = nx;
                n.y = ny;
                true
            }
            _ => false,
        }
    }

    pub fn sync_all_entrances(&mut self) -> bool {
        let ids: Vec<String> = self.containers.iter().map(|c| c.id.clone()).collect();
        let mut changed = false;
        for id in ids {
            changed |= self.sync_entrance(&id);
        }
        changed
    }

    /// Кратчайший путь (по метрам рёбер, закрытые проходы пропускаются) между узлами.
    /// Один проход Дейкстры от узла `from`: расстояния до всех узлов и предки.
    /// Все расстояния «склад → контейнер» считаются одним проходом вместо Дейкстры
    /// на каждый контейнер (этап A, A22).
    fn dijkstra_from<'a>(
        &'a self,
        from: &'a str,
    ) -> Option<(
        std::collections::HashMap<&'a str, f64>,
        std::collections::HashMap<&'a str, &'a str>,
    )> {
        use std::collections::{HashMap, HashSet};
        let mut dist: HashMap<&str, f64> = HashMap::new();
        let mut prev: HashMap<&str, &str> = HashMap::new();
        let mut done: HashSet<&str> = HashSet::new();
        for n in &self.nodes {
            dist.insert(n.id.as_str(), f64::INFINITY);
        }
        if !dist.contains_key(from) {
            return None;
        }
        dist.insert(from, 0.0);
        while let Some((cur, cur_d)) = {
            let mut best: Option<(&str, f64)> = None;
            for (id, d) in dist.iter() {
                if done.contains(*id) || !d.is_finite() {
                    continue;
                }
                if best.map(|(_, bd)| *d < bd).unwrap_or(true) {
                    best = Some((id, *d));
                }
            }
            best
        } {
            done.insert(cur);
            for e in self.edges.iter().filter(|e| !e.closed) {
                let (a, b) = if e.a == cur {
                    (e.a.as_str(), e.b.as_str())
                } else if e.b == cur {
                    (e.b.as_str(), e.a.as_str())
                } else {
                    continue;
                };
                if done.contains(b) || !dist.contains_key(b) {
                    continue;
                }
                let nd = cur_d + e.distance_m.max(0.0);
                if nd < *dist.get(b).unwrap_or(&f64::INFINITY) {
                    dist.insert(b, nd);
                    prev.insert(b, a);
                }
            }
        }
        Some((dist, prev))
    }

    fn shortest(&self, from: &str, to: &str) -> Option<(f64, Vec<String>)> {
        let (dist, prev) = self.dijkstra_from(from)?;
        let d = *dist.get(to)?;
        if !d.is_finite() {
            return None;
        }
        let mut path = vec![to.to_string()];
        let mut k = to;
        while let Some(p) = prev.get(k) {
            path.push(p.to_string());
            k = p;
        }
        path.reverse();
        Some((d, path))
    }

    /// Расстояния от склада до входа каждого контейнера, м: один проход Дейкстры
    /// на всю территорию. Возвращает пустую карту, если склад не соединён с входами.
    pub fn warehouse_distances_m(&self) -> std::collections::HashMap<String, f64> {
        let mut out = std::collections::HashMap::new();
        let Some((dist, _)) = self.dijkstra_from("W") else {
            return out;
        };
        for c in &self.containers {
            if let Some(d) = dist.get(c.entrance_node.as_str()) {
                if d.is_finite() {
                    out.insert(c.id.clone(), *d);
                }
            }
        }
        out
    }

    /// Текущее расстояние от склада до входа контейнера по проходам, м.
    pub fn warehouse_distance_m(&self, container_id: &str) -> Option<f64> {
        let c = self.container(container_id)?;
        self.shortest("W", &c.entrance_node).map(|(d, _)| d)
    }

    /// Задаёт расстояние «склад → контейнер»: масштабирует подходные рёбра кратчайшего
    /// пути. Лестница 1 → 2 этаж в масштабирование не входит — у неё отдельное поле,
    /// иначе правка 5-го контейнера меняла бы 6–8-й и саму лестницу.
    pub fn set_warehouse_distance_m(&mut self, container_id: &str, meters: f64) -> bool {
        if !meters.is_finite() || meters <= 0.0 {
            return false;
        }
        let target = (meters * 10.0).round() / 10.0;
        let entrance = match self.container(container_id) {
            Some(c) => c.entrance_node.clone(),
            None => return false,
        };
        let (current, path) = match self.shortest("W", &entrance) {
            Some(v) => v,
            None => return false,
        };
        if current <= 0.0 || path.len() < 2 {
            return false;
        }
        // Фиксированная часть пути — рёбра лестницы.
        let mut fixed = 0.0;
        for pair in path.windows(2) {
            let (a, b) = (pair[0].clone(), pair[1].clone());
            for e in self.edges.iter() {
                if ((e.a == a && e.b == b) || (e.a == b && e.b == a)) && self.is_stairs_edge(e) {
                    fixed += e.distance_m;
                }
            }
        }
        let scalable = current - fixed;
        let want = target - fixed;
        // Ближе лестницы верхний контейнер оказаться не может — не выдумываем значения.
        if scalable <= 0.0 || want < 1.0 {
            return false;
        }
        let k = want / scalable;
        let mut changed = false;
        for pair in path.windows(2) {
            let (a, b) = (pair[0].clone(), pair[1].clone());
            for e in self.edges.iter_mut() {
                let on_path = (e.a == a && e.b == b) || (e.a == b && e.b == a);
                if !on_path || e.distance_m <= 0.0 {
                    continue;
                }
                let stairs = {
                    let ea = e.a.clone();
                    let eb = e.b.clone();
                    self.nodes
                        .iter()
                        .find(|n| n.id == ea)
                        .map(|n| n.kind)
                        .zip(self.nodes.iter().find(|n| n.id == eb).map(|n| n.kind))
                        .map(|(ka, kb)| {
                            matches!(
                                (ka, kb),
                                (NodeKind::StairsBottom, NodeKind::StairsTop)
                                    | (NodeKind::StairsTop, NodeKind::StairsBottom)
                            )
                        })
                        .unwrap_or(false)
                };
                if stairs {
                    continue;
                }
                // Минимум 1 м: нулевое ребро ломает граф и импорт/экспорт.
                let nd = ((e.distance_m * k) * 10.0).round() / 10.0;
                let nd = nd.clamp(1.0, 1000.0);
                if (e.distance_m - nd).abs() > 1e-9 {
                    e.distance_m = nd;
                    changed = true;
                }
            }
        }
        changed
    }

    fn is_stairs_edge(&self, e: &MapEdge) -> bool {
        let a = self.nodes.iter().find(|n| n.id == e.a).map(|n| n.kind);
        let b = self.nodes.iter().find(|n| n.id == e.b).map(|n| n.kind);
        matches!(
            (a, b),
            (Some(NodeKind::StairsBottom), Some(NodeKind::StairsTop))
                | (Some(NodeKind::StairsTop), Some(NodeKind::StairsBottom))
        )
    }

    /// Расстояние лестницы с первого на второй этаж, м.
    pub fn stairs_m(&self) -> Option<f64> {
        self.edges
            .iter()
            .find(|e| self.is_stairs_edge(e))
            .map(|e| e.distance_m)
    }

    /// Задаёт расстояние лестницы 1 → 2 этаж, м.
    pub fn set_stairs_m(&mut self, meters: f64) -> bool {
        if !meters.is_finite() || meters <= 0.0 {
            return false;
        }
        let meters = meters.clamp(1.0, 100.0);
        let v = (meters * 10.0).round() / 10.0;
        let edge_id = match self
            .edges
            .iter()
            .find(|e| self.is_stairs_edge(e))
            .map(|e| e.id.clone())
        {
            Some(id) => id,
            None => return false,
        };
        match self.edges.iter_mut().find(|e| e.id == edge_id) {
            Some(e) if (e.distance_m - v).abs() > 1e-9 => {
                e.distance_m = v;
                true
            }
            _ => false,
        }
    }

    /// Снимок длин рёбер схемы: (идентификатор ребра, метры).
    pub fn edge_distances(&self) -> Vec<(String, f64)> {
        self.edges.iter().map(|e| (e.id.clone(), e.distance_m)).collect()
    }

    /// Возвращает перечисленные рёбра к прежним длинам (для отмены правки расстояний).
    /// false — если ни одно ребро не изменилось.
    pub fn restore_edge_distances(&mut self, prev: &[(String, f64)]) -> bool {
        let mut changed = false;
        for (id, meters) in prev {
            if let Some(e) = self.edges.iter_mut().find(|e| &e.id == id) {
                if (e.distance_m - *meters).abs() > 1e-9 {
                    e.distance_m = *meters;
                    changed = true;
                }
            }
        }
        changed
    }

    /// Старая ли это схема? Позиции не проверяем: в v0.5.0 контейнеры можно было
    /// перетаскивать, и заказчик как раз выстраивал их в ряд вручную. Заменяем схему
    /// только если пользователь не менял ничего, кроме позиций: размеры 36×20,
    /// все 20 рёбер на стандартных метрах, нет закрытых проходов и настройки по умолчанию.
    pub fn is_legacy_default(&self) -> bool {
        let mut matched = 0;
        for id in ["К01", "К02", "К03", "К04"] {
            if let Some(c) = self.container(id) {
                if (c.w - 36.0).abs() < 0.01 && (c.h - 20.0).abs() < 0.01 {
                    matched += 1;
                }
            }
        }
        if matched < 4 {
            return false;
        }
        if self.settings != Settings::default() {
            return false;
        }
        if self.edges.iter().any(|e| e.closed) {
            return false;
        }
        // Расстояния старой схемы по идентификаторам рёбер: любая правка пользователя
        // даёт несовпадение и сохраняет его данные.
        if self.edges.len() != LEGACY_EDGES.len() {
            return false;
        }
        self.edges.iter().all(|e| {
            LEGACY_EDGES
                .iter()
                .find(|(id, _)| *id == e.id)
                .map(|(_, d)| (e.distance_m - d).abs() < 0.05)
                .unwrap_or(false)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lower_of(upper: &str) -> String {
        let n: u8 = upper.trim_start_matches('К').parse().unwrap();
        format!("К0{}", n - 4)
    }

    #[test]
    fn seed_row_is_flush_and_rotated() {
        let t = seed_territory();
        let mut spans: Vec<(f64, f64)> = Vec::new();
        for id in ["К01", "К02", "К03", "К04"] {
            let c = t.container(id).expect("container");
            assert_eq!(c.w, 20.0, "{}: узкий торец к складу", id);
            assert_eq!(c.h, 36.0, "{}: вытянутая сторона от склада", id);
            assert_eq!(c.y, ROW_TOP, "{}: общий верхний край", id);
            spans.push((c.x, c.x + c.w));
        }
        spans.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        for w in spans.windows(2) {
            assert!((w[0].1 - w[1].0).abs() < 1e-9, "ряд должен быть вплотную");
        }
        for id in ["К05", "К06", "К07", "К08"] {
            let up = t.container(id).expect("container");
            let low = t.container(&lower_of(id)).expect("lower");
            assert_eq!(up.level, 2);
            assert_eq!((up.x, up.y), (low.x, low.y), "{id} стоит над нижним");
        }
    }

    #[test]
    fn entrances_face_warehouse() {
        let t = seed_territory();
        for id in ["К01", "К02", "К03", "К04", "К05", "К06", "К07", "К08"] {
            let c = t.container(id).unwrap();
            let e = t.nodes.iter().find(|n| n.id == c.entrance_node).unwrap();
            assert!((e.y - (c.y + c.h)).abs() < 1e-9, "{}: вход на грани к складу", id);
            assert!((e.x - (c.x + c.w / 2.0)).abs() < 1e-9, "{}: вход по центру торца", id);
        }
    }

    #[test]
    fn entrance_follows_container() {
        let mut t = seed_territory();
        // set_container_position сам переставляет вход вместе с контейнером.
        assert!(t.set_container_position("К02", 70.0, 40.0));
        let c = t.container("К02").unwrap().clone();
        let e = t.nodes.iter().find(|n| n.id == "E2").unwrap().clone();
        assert!((e.x - (c.x + c.w / 2.0)).abs() < 1e-9);
        assert!((e.y - (c.y + c.h)).abs() < 1e-9);
    }

    #[test]
    fn warehouse_distance_scales_edges() {
        let mut t = seed_territory();
        let before = t.warehouse_distance_m("К01").unwrap();
        assert!((before - 67.0).abs() < 0.01, "45 + 22 = 67, получено {before}");
        assert!(t.set_warehouse_distance_m("К01", 30.0));
        let after = t.warehouse_distance_m("К01").unwrap();
        assert!((after - 30.0).abs() < 0.05, "получено {after}");
        let k02 = t.warehouse_distance_m("К02").unwrap();
        assert!(k02 > after, "2-й дальше 1-го: {k02} vs {after}");
    }

    #[test]
    fn bench_warehouse_distances_bulk_vs_per_container() {
        use std::time::Instant;
        let t = seed_territory();
        let rounds = 200;
        let start = Instant::now();
        let mut sink = 0.0;
        for _ in 0..rounds {
            for c in &t.containers {
                sink += t.warehouse_distance_m(&c.id).unwrap_or(0.0);
            }
        }
        let per_container = start.elapsed().as_secs_f64() / f64::from(rounds) * 1000.0;
        let start = Instant::now();
        for _ in 0..rounds {
            let d = t.warehouse_distances_m();
            sink += d.values().sum::<f64>();
        }
        let bulk = start.elapsed().as_secs_f64() / f64::from(rounds) * 1000.0;
        eprintln!(
            "расстояния: {} контейнеров, по одному {:.3} мс, одним проходом {:.3} мс, выигрыш ×{:.1} (sink {:.0})",
            t.containers.len(),
            per_container,
            bulk,
            per_container / bulk.max(1e-9),
            sink
        );
    }

    #[test]
    fn warehouse_distances_match_per_container_queries() {
        // A22: один проход Дейкстры на всю территорию даёт те же числа, что
        // запрос на каждый контейнер.
        let mut t = seed_territory();
        let all = t.warehouse_distances_m();
        assert_eq!(all.len(), t.containers.len());
        for c in &t.containers {
            let one = t.warehouse_distance_m(&c.id).unwrap();
            let bulk = all.get(&c.id).copied().unwrap();
            assert!((one - bulk).abs() < 1e-9, "{}: {} vs {}", c.id, one, bulk);
        }
        assert!(t.set_warehouse_distance_m("К05", 120.0));
        let after = t.warehouse_distances_m();
        let one = t.warehouse_distance_m("К05").unwrap();
        assert!((one - after["К05"]).abs() < 1e-9, "после правки: {} vs {}", one, after["К05"]);
    }

    #[test]
    fn stairs_distance_is_editable() {
        let mut t = seed_territory();
        assert_eq!(t.stairs_m(), Some(6.0));
        assert!(t.set_stairs_m(14.0));
        assert_eq!(t.stairs_m(), Some(14.0));
        assert!(!t.set_stairs_m(-1.0));
    }

    /// Собирает схему ровно как в v0.5.0: горизонтальные контейнеры 36×20 и старые метры.
    fn legacy_board() -> Territory {
        let mut old = seed_territory();
        for c in old.containers.iter_mut() {
            c.w = 36.0;
            c.h = 20.0;
        }
        old.edges.retain(|e| LEGACY_EDGES.iter().any(|(id, _)| *id == e.id));
        for e in old.edges.iter_mut() {
            e.distance_m = LEGACY_EDGES.iter().find(|(id, _)| *id == e.id).unwrap().1;
            e.closed = false;
        }
        old
    }

    #[test]
    fn upper_distance_does_not_touch_stairs() {
        let mut t = seed_territory();
        let stairs_before = t.stairs_m().unwrap();
        assert!(t.set_warehouse_distance_m("К05", 40.0));
        let stairs_after = t.stairs_m().unwrap();
        assert!(
            (stairs_before - stairs_after).abs() < 1e-9,
            "лестница изменилась: {stairs_before} -> {stairs_after}"
        );
        let d5 = t.warehouse_distance_m("К05").unwrap();
        assert!((d5 - 40.0).abs() < 0.1, "до К05 {d5}");
        // Сосед по ряду меняется согласованно, но не скачком.
        let d6 = t.warehouse_distance_m("К06").unwrap();
        assert!(d6 > d5 && d6 < 60.0, "до К06 {d6}");
    }

    #[test]
    fn edges_do_not_cross_containers() {
        let t = seed_territory();
        // Пересечение отрезка с прямоугольником, сжатым на 0.5 (касание грани не считается).
        fn crosses(a: (f64, f64), b: (f64, f64), r: (f64, f64, f64, f64)) -> bool {
            let (x0, y0, x1, y1) = (r.0 + 0.5, r.1 + 0.5, r.2 - 0.5, r.3 - 0.5);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let (mut t0, mut t1) = (0.0f64, 1.0f64);
            for &(p, q) in &[(-dx, a.0 - x0), (dx, x1 - a.0), (-dy, a.1 - y0), (dy, y1 - a.1)] {
                if p.abs() < 1e-12 {
                    if q < 0.0 {
                        return false;
                    }
                    continue;
                }
                let r = q / p;
                if p < 0.0 {
                    if r > t1 {
                        return false;
                    }
                    if r > t0 {
                        t0 = r;
                    }
                } else {
                    if r < t0 {
                        return false;
                    }
                    if r < t1 {
                        t1 = r;
                    }
                }
            }
            t1 - t0 > 1e-9
        }
        let pos = |id: &str| {
            t.nodes
                .iter()
                .find(|n| n.id == id)
                .map(|n| (n.x, n.y))
                .unwrap_or_else(|| panic!("нет узла {id}"))
        };
        for e in &t.edges {
            let (a, b) = (pos(&e.a), pos(&e.b));
            for c in &t.containers {
                assert!(
                    !crosses(a, b, (c.x, c.y, c.x + c.w, c.y + c.h)),
                    "ребро {} ({}-{}) проходит сквозь {}",
                    e.id,
                    e.a,
                    e.b,
                    c.name
                );
            }
        }
    }

    #[test]
    fn legacy_default_detected() {
        let mut old = legacy_board();
        // Заказчик вручную выстроил контейнеры в ряд — это всё ещё старая схема.
        let pos = [("К01", 20.0, 100.0), ("К02", 60.0, 100.0), ("К03", 100.0, 100.0), ("К04", 140.0, 100.0)];
        for (id, x, y) in pos {
            let c = old.container_mut(id).unwrap();
            c.x = x;
            c.y = y;
        }
        assert!(old.is_legacy_default());
        assert!(!seed_territory().is_legacy_default(), "новая схема не старая");
    }
}
