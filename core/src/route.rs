//! Маршрутизация пешего сборщика: граф территории, Dijkstra, оптимизация порядка обхода.
//!
//! Два уровня маршрутизации:
//! 1. Внутри контейнера: секции посещаются по возрастанию (от входа вглубь), без возвратов
//!    к пройденным секциям; ролики одной ячейки объединяются в одну остановку.
//! 2. На территории: кратчайшие расстояния между входами контейнеров считаются алгоритмом
//!    Дейкстры по графу пешеходных путей с учётом направления лестницы (подъём/спуск),
//!    затем порядок посещения оптимизируется точным алгоритмом Хелда–Карпа (мало точек)
//!    или эвристикой «ближайший сосед + 2-opt / Or-opt» (много точек).
//! Маршрут всегда начинается и заканчивается в здании склада.

use crate::model::{ContainerKind, Location, NodeKind, StorageKind, Territory};
use serde::{Deserialize, Serialize};

use std::cmp::Ordering;
use std::collections::{BTreeMap, BinaryHeap, HashMap};

pub const INF: f64 = 1e18;

#[derive(Clone, Debug)]
struct QItem {
    cost: f64,
    node: usize,
}
impl PartialEq for QItem {
    fn eq(&self, other: &Self) -> bool {
        self.cost == other.cost
    }
}
impl Eq for QItem {}
impl PartialOrd for QItem {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for QItem {
    fn cmp(&self, other: &Self) -> Ordering {
        other.cost.partial_cmp(&self.cost).unwrap_or(Ordering::Equal)
    }
}

#[derive(Clone, Debug)]
pub struct AdjEdge {
    pub to: usize,
    pub meters: f64,
    /// Ребро лестницы: при движении «вверх» (к узлу StairsTop) добавляется штраф подъёма.
    pub stairs_up: bool,
    pub stairs_down: bool,
}

/// Граф пешеходных путей территории (ребра с `closed == true` исключаются).
#[derive(Clone, Debug)]
pub struct WalkGraph {
    pub node_ids: Vec<String>,
    pub index: HashMap<String, usize>,
    pub adj: Vec<Vec<AdjEdge>>,
    pub node_kind: Vec<NodeKind>,
    pub warehouse: Option<usize>,
}

impl WalkGraph {
    pub fn build(t: &Territory) -> WalkGraph {
        let mut node_ids = Vec::with_capacity(t.nodes.len());
        let mut index = HashMap::new();
        let mut node_kind = Vec::with_capacity(t.nodes.len());
        for n in &t.nodes {
            index.insert(n.id.clone(), node_ids.len());
            node_ids.push(n.id.clone());
            node_kind.push(n.kind);
        }
        let mut adj = vec![Vec::new(); node_ids.len()];
        for e in &t.edges {
            if e.closed {
                continue;
            }
            let (a, b) = match (index.get(&e.a), index.get(&e.b)) {
                (Some(&a), Some(&b)) if a != b => (a, b),
                _ => continue,
            };
            let a_bottom = node_kind[a] == NodeKind::StairsBottom;
            let b_top = node_kind[b] == NodeKind::StairsTop;
            let a_top = node_kind[a] == NodeKind::StairsTop;
            let b_bottom = node_kind[b] == NodeKind::StairsBottom;
            // Лестничным считается только ребро между низом и верхом лестницы;
            // подходы к лестнице с земли — обычные горизонтальные ребра.
            let (up_ab, down_ab) = if a_bottom && b_top {
                (true, false)
            } else if a_top && b_bottom {
                (false, true)
            } else {
                (false, false)
            };
            // Дейкстра требует неотрицательных весов: битые/отрицательные значения обнуляем.
            let meters = if e.distance_m.is_finite() { e.distance_m.max(0.0) } else { 0.0 };
            adj[a].push(AdjEdge {
                to: b,
                meters,
                stairs_up: up_ab,
                stairs_down: down_ab,
            });
            adj[b].push(AdjEdge {
                to: a,
                meters,
                stairs_up: down_ab,
                stairs_down: up_ab,
            });
        }
        let warehouse = t.nodes.iter().position(|n| n.kind == NodeKind::Warehouse);
        WalkGraph {
            node_ids,
            index,
            adj,
            node_kind,
            warehouse,
        }
    }

    /// Дейкстра от узла `src` с учётом условной стоимости подъёма/спуска.
    /// Возвращает (стоимость критерия, родители, фактические метры).
    pub fn dijkstra(&self, t: &Territory, src: usize) -> (Vec<f64>, Vec<usize>, Vec<f64>) {
        let n = self.node_ids.len();
        let mut dist = vec![INF; n];
        let mut prev = vec![usize::MAX; n];
        let mut meters = vec![0.0; n];
        let mut heap = BinaryHeap::new();
        dist[src] = 0.0;
        heap.push(QItem {
            cost: 0.0,
            node: src,
        });
        let max_pops: usize = self.adj.iter().map(|a| a.len()).sum::<usize>().saturating_add(4);
        let mut pops = 0usize;
        while let Some(QItem { cost, node }) = heap.pop() {
            pops += 1;
            if pops > max_pops {
                break;
            }
            if cost > dist[node] + 1e-12 {
                continue;
            }
            for e in &self.adj[node] {
                let raw_pen = if e.stairs_up {
                    t.settings.climb_penalty_m
                } else if e.stairs_down {
                    t.settings.descent_penalty_m
                } else {
                    0.0
                };
                let pen = if raw_pen.is_finite() { raw_pen.max(0.0) } else { 0.0 };
                let nc = cost + e.meters + pen;
                if nc + 1e-12 < dist[e.to] {
                    dist[e.to] = nc;
                    meters[e.to] = meters[node] + e.meters;
                    prev[e.to] = node;
                    heap.push(QItem {
                        cost: nc,
                        node: e.to,
                    });
                }
            }
        }
        (dist, prev, meters)
    }

    pub fn path(&self, prev: &[usize], src: usize, dst: usize) -> Vec<String> {
        if dst == src {
            return vec![self.node_ids[src].clone()];
        }
        if prev.get(dst).copied().unwrap_or(usize::MAX) == usize::MAX {
            return Vec::new();
        }
        let mut path = vec![dst];
        let mut cur = dst;
        while cur != src && prev[cur] != usize::MAX {
            cur = prev[cur];
            path.push(cur);
        }
        path.reverse();
        path.into_iter().map(|i| self.node_ids[i].clone()).collect()
    }
}

/// Ячейка хранения: ролики в одной секции одного уровня (или в общей куче) объединяются.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct StopCell {
    pub section: u32,
    pub level: u8,
    pub note: String,
    pub roll_ids: Vec<String>,
    pub depth_m: f64,
    pub code: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct RouteStop {
    pub order: usize,
    pub container_id: String,
    pub container_name: String,
    pub container_kind: String,
    pub level: u8,
    pub entrance_node: String,
    pub reachable: bool,
    pub cells: Vec<StopCell>,
    pub roll_count: usize,
    /// Метры по территории от предыдущей точки до входа в контейнер.
    pub travel_m: f64,
    /// Узлы графа по пути к этому контейнеру.
    pub path_nodes: Vec<String>,
    /// Подъёмы по лестнице на участке пути.
    pub climbs: u32,
    pub descents: u32,
    /// Метры внутри контейнера (от входа до самой глубокой нужной секции и обратно).
    pub inside_m: f64,
    /// Условные «внутренние подъёмы» (ролики на верхнем уровне стеллажа).
    pub inside_climbs: u32,
    pub roll_ids: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Route {
    pub order_optimized_by: String,
    /// Фактическая длина пешего пути, м (территория + внутри контейнеров).
    pub total_m: f64,
    pub outside_m: f64,
    pub inside_m: f64,
    /// Критерий оптимизации: метры + условные штрафы лестницы.
    pub cost: f64,
    pub climbs: u32,
    pub descents: u32,
    pub return_climbs: u32,
    pub return_descents: u32,
    pub return_m: f64,
    pub minutes: f64,
    pub stops: Vec<RouteStop>,
    /// Ролики, до которых невозможно дойти (закрытые проходы, нет пути и т.п.).
    pub unreachable: Vec<String>,
    pub containers: Vec<String>,
    pub total_rolls: usize,
    /// Узлы графа в порядке обхода: склад → остановки → склад.
    /// Нужен для отрисовки пути и анимации движения по карте.
    #[serde(default)]
    pub map_path: Vec<String>,
}

#[derive(Clone, Debug)]
struct Point {
    container_id: String,
    container_name: String,
    container_kind: String,
    level: u8,
    entrance_node: String,
    entrance_idx: Option<usize>,
    cells: Vec<StopCell>,
    roll_ids: Vec<String>,
    inside_m: f64,
    inside_climbs: u32,
}

/// Объединяет ролики контейнера в ячейки; возвращает (ячейки, метры внутри, внутр. подъёмы).
fn cells_for(
    t: &Territory,
    container_id: &str,
    locations: &[&Location],
    roll_ids: &[String],
) -> (Vec<StopCell>, f64, u32) {
    let cont = t.container(container_id);
    let mut by_key: BTreeMap<(u32, u8, String), Vec<String>> = BTreeMap::new();
    for (loc, rid) in locations.iter().zip(roll_ids.iter()) {
        let key = match loc.storage {
            StorageKind::Rack => (loc.section, loc.level, String::new()),
            StorageKind::Pile => (1, 1, loc.note.trim().to_string()),
        };
        by_key.entry(key).or_default().push(rid.clone());
    }
    let kind = cont.map(|c| c.kind).unwrap_or(ContainerKind::Regular);
    let cname = cont
        .map(|c| c.name.clone())
        .unwrap_or_else(|| container_id.to_string());
    let mut cells = Vec::new();
    for ((section, level, note), roll_ids) in by_key {
        let depth = cont.map(|c| c.section_depth_m(section)).unwrap_or(0.0);
        let code = match kind {
            ContainerKind::Small => {
                if note.is_empty() {
                    format!("{} / Общая куча", cname)
                } else {
                    format!("{} / Общая куча ({})", cname, note)
                }
            }
            _ => {
                let mut code = format!("{} / С{:02} / У{:02}", cname, section, level);
                let outside = cont
                    .map(|c| {
                        section == 0
                            || section > c.bays()
                            || level == 0
                            || level as u32 > c.shelf_count()
                    })
                    .unwrap_or(false);
                if outside {
                    code.push_str(" (вне настроенных отсеков/полок)");
                }
                code
            }
        };
        cells.push(StopCell {
            section,
            level,
            note,
            roll_ids,
            depth_m: depth,
            code,
        });
    }
    // Секции по возрастанию от входа вглубь, уровни — снизу вверх.
    cells.sort_by(|a, b| {
        a.section
            .cmp(&b.section)
            .then(a.level.cmp(&b.level))
            .then(a.note.cmp(&b.note))
    });
    let (inside_m, inside_climbs) = match cont {
        Some(c) if c.kind.has_racks() => {
            let max_depth = cells.iter().map(|c| c.depth_m).fold(0.0_f64, f64::max);
            // Лестница нужна, чтобы дотянуться до самой верхней полки контейнера;
            // число полок настраивается, поэтому «верх» берётся из контейнера.
            let top_level = c.shelf_count();
            let has_top_level = top_level >= 2
                && cells
                    .iter()
                    .any(|cell| u32::from(cell.level) >= top_level);
            (2.0 * max_depth, if has_top_level { 1 } else { 0 })
        }
        _ => (0.0, 0),
    };
    (cells, inside_m, inside_climbs)
}

/// Группирует ролики по контейнерам. Возвращает ошибки для роликов с неизвестным контейнером.
fn build_points(
    t: &Territory,
    rolls: &[(String, Location)],
) -> (Vec<Point>, Vec<String>) {
    let mut map: BTreeMap<String, (Vec<Location>, Vec<String>)> = BTreeMap::new();
    let mut unreachable: Vec<String> = Vec::new();
    for (rid, loc) in rolls {
        if t.container(&loc.container).is_none() {
            unreachable.push(rid.clone());
            continue;
        }
        let entry = map.entry(loc.container.clone()).or_default();
        entry.0.push(loc.clone());
        entry.1.push(rid.clone());
    }
    let mut points = Vec::new();
    for (cid, (locs, rids)) in map {
        let c = t.container(&cid).cloned().unwrap();
        let refs: Vec<&Location> = locs.iter().collect();
        let (cells, inside_m, inside_climbs) = cells_for(t, &cid, &refs, &rids);
        points.push(Point {
            container_id: cid,
            container_name: c.name.clone(),
            container_kind: c.kind.label().to_string(),
            level: c.level,
            entrance_node: c.entrance_node.clone(),
            entrance_idx: None,
            cells,
            roll_ids: rids,
            inside_m,
            inside_climbs,
        });
    }
    (points, unreachable)
}

/// Строит оптимальный маршрут от здания склада и обратно.
/// `rolls` — список (id ролика, местоположение).
pub fn build_route(t: &Territory, rolls: &[(String, Location)]) -> Route {
    let graph = WalkGraph::build(t);
    let wh = match graph.warehouse {
        Some(w) => w,
        None => {
            return Route {
                order_optimized_by: "нет здания склада на схеме".to_string(),
                total_m: 0.0,
                outside_m: 0.0,
                inside_m: 0.0,
                cost: 0.0,
                climbs: 0,
                descents: 0,
                return_climbs: 0,
                return_descents: 0,
                return_m: 0.0,
                minutes: 0.0,
                stops: Vec::new(),
                unreachable: rolls.iter().map(|(r, _)| r.clone()).collect(),
                containers: Vec::new(),
                total_rolls: rolls.len(),
                map_path: Vec::new(),
            };
        }
    };
    let (dist_wh, prev_wh, _m_wh) = graph.dijkstra(t, wh);
    let (points_raw, mut unreachable) = build_points(t, rolls);
    let mut points = points_raw;
    // Отбрасываем недостижимые из здания точки (закрытые проходы, обрыв графа).
    points.retain(|p| {
        let idx = graph.index.get(&p.entrance_node).copied();
        let ok = match idx {
            Some(i) => dist_wh[i] < INF / 2.0,
            None => false,
        };
        if !ok {
            unreachable.extend(p.roll_ids.clone());
        }
        ok
    });
    for p in points.iter_mut() {
        p.entrance_idx = graph.index.get(&p.entrance_node).copied();
    }
    if points.is_empty() {
        return Route {
            order_optimized_by: "—".to_string(),
            total_m: 0.0,
            outside_m: 0.0,
            inside_m: 0.0,
            cost: 0.0,
            climbs: 0,
            descents: 0,
            return_climbs: 0,
            return_descents: 0,
            return_m: 0.0,
            minutes: 0.0,
            stops: Vec::new(),
            unreachable,
            containers: Vec::new(),
            total_rolls: rolls.len(),
            map_path: Vec::new(),
        };
    }

    let m = points.len();
    let wh_idx = wh;
    // Матрица попарных расстояний между входами (Дейкстра от каждого входа + от склада).
    let mut pair = vec![vec![INF; m]; m];
    let mut pair_m = vec![vec![0.0; m]; m];
    let mut paths: Vec<Vec<Vec<String>>> = vec![vec![Vec::new(); m]; m];
    let mut dijk: Vec<(Vec<f64>, Vec<usize>, Vec<f64>)> = Vec::with_capacity(m);
    for (i, p) in points.iter().enumerate() {
        let src = p.entrance_idx.unwrap();
        let (d, pr, mt) = graph.dijkstra(t, src);
        for (j, q) in points.iter().enumerate() {
            if i == j {
                continue;
            }
            let dst = q.entrance_idx.unwrap();
            if d[dst] < INF / 2.0 {
                pair[i][j] = d[dst];
                pair_m[i][j] = mt[dst];
            }
        }
        dijk.push((d, pr, mt));
    }
    // Пути для восстановления маршрута.
    for i in 0..m {
        for j in 0..m {
            if i != j {
                paths[i][j] = graph.path(&dijk[i].1, points[i].entrance_idx.unwrap(), points[j].entrance_idx.unwrap());
            }
        }
    }
    // Путь от склада до i и обратная стоимость i -> склад (граф неориентирован по метрам,
    // но штрафы лестницы направленные, поэтому считаем обратный путь отдельно).
    let mut from_wh = vec![INF; m];
    let mut from_wh_m = vec![0.0; m];
    let mut to_wh = vec![INF; m];
    let mut to_wh_m = vec![0.0; m];
    let mut wh_paths: Vec<Vec<String>> = vec![Vec::new(); m];
    for i in 0..m {
        let ei = points[i].entrance_idx.unwrap();
        from_wh[i] = dist_wh[ei];
        from_wh_m[i] = dijk_from(&graph, t, wh, ei).2;
        wh_paths[i] = graph.path(&prev_wh, wh, ei);
        let (d, _, mt) = &dijk[i];
        to_wh[i] = d[wh_idx];
        to_wh_m[i] = mt[wh_idx];
    }

    let order = if m == 1 {
        vec![0usize]
    } else if m <= 14 {
        held_karp(&from_wh, &to_wh, &pair)
    } else {
        heuristic_order(&from_wh, &to_wh, &pair)
    };
    let order_optimized_by = if m <= 14 {
        format!("точный алгоритм Хелда–Карпа ({} точек)", m)
    } else {
        format!("эвристика: ближайший сосед + 2-opt/Or-opt ({} точек)", m)
    };

    // Сборка маршрута в порядке `order`.
    let mut stops: Vec<RouteStop> = Vec::new();
    let mut total_cost = 0.0;
    let mut outside_m = 0.0;
    let mut inside_m = 0.0;
    let mut climbs = 0u32;
    let mut descents = 0u32;
    let mut prev_i: Option<usize> = None;
    for (pos, &i) in order.iter().enumerate() {
        let p = &points[i];
        let (leg_cost, leg_m, leg_up, leg_down, path_nodes) = match prev_i {
            None => (
                from_wh[i],
                from_wh_m[i],
                count_climbs(t, &graph, &wh_paths[i]),
                count_descents(&graph, &wh_paths[i]),
                wh_paths[i].clone(),
            ),
            Some(pi) => {
                let pn = paths[pi][i].clone();
                (
                    pair[pi][i],
                    pair_m[pi][i],
                    count_climbs(t, &graph, &pn),
                    count_descents(&graph, &pn),
                    pn,
                )
            }
        };
        total_cost += leg_cost + p.inside_m;
        outside_m += leg_m;
        inside_m += p.inside_m;
        climbs += leg_up;
        descents += leg_down;
        stops.push(RouteStop {
            order: pos + 1,
            container_id: p.container_id.clone(),
            container_name: p.container_name.clone(),
            container_kind: p.container_kind.clone(),
            level: p.level,
            entrance_node: p.entrance_node.clone(),
            reachable: true,
            cells: p.cells.clone(),
            roll_count: p.roll_ids.len(),
            travel_m: round1(leg_m),
            path_nodes,
            climbs: leg_up,
            descents: leg_down,
            inside_m: round1(p.inside_m),
            inside_climbs: p.inside_climbs,
            roll_ids: p.roll_ids.clone(),
        });
        prev_i = Some(i);
    }
    // Возврат в здание склада.
    let last = *order.last().unwrap();
    let ret_cost = to_wh[last];
    let ret_m = to_wh_m[last];
    let ret_path = graph.path(&dijk[last].1, points[last].entrance_idx.unwrap(), wh_idx);
    let ret_climbs = count_climbs(t, &graph, &ret_path);
    let ret_descents = count_descents(&graph, &ret_path);
    total_cost += ret_cost;
    outside_m += ret_m;

    // Полный путь по узлам для карты и анимации.
    let mut map_path: Vec<String> = Vec::new();
    if let Some(&first) = order.first() {
        map_path.extend(wh_paths[first].iter().cloned());
        let mut prev = first;
        for &i in order.iter().skip(1) {
            for n in paths[prev][i].iter().skip(1) {
                map_path.push(n.clone());
            }
            prev = i;
        }
        for n in ret_path.iter().skip(1) {
            map_path.push(n.clone());
        }
    }

    let all_climbs = climbs + ret_climbs;
    let all_descents = descents + ret_descents;
    let inside_ascents: u32 = points.iter().map(|p| p.inside_climbs).sum();
    let speed = t.settings.walk_speed_m_per_min.max(1.0);
    let minutes = (outside_m + inside_m) / speed
        + (all_climbs + inside_ascents) as f64 * t.settings.climb_seconds / 60.0
        + all_descents as f64 * t.settings.descent_seconds / 60.0
        + 0.25 * rolls.len() as f64;

    Route {
        order_optimized_by,
        total_m: round1(outside_m + inside_m),
        outside_m: round1(outside_m),
        inside_m: round1(inside_m),
        cost: round1(total_cost),
        climbs: all_climbs,
        descents: all_descents,
        return_climbs: ret_climbs,
        return_descents: ret_descents,
        return_m: round1(ret_m),
        minutes: round1(minutes),
        stops,
        unreachable,
        containers: order.iter().map(|&i| points[i].container_id.clone()).collect(),
        total_rolls: rolls.len(),
        map_path,
    }
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn dijk_from(g: &WalkGraph, t: &Territory, src: usize, dst: usize) -> (f64, Vec<usize>, f64) {
    let (d, p, m) = g.dijkstra(t, src);
    (d[dst], p, m[dst])
}

fn count_climbs(t: &Territory, g: &WalkGraph, path: &[String]) -> u32 {
    let mut n = 0;
    for w in path.windows(2) {
        if let (Some(&a), Some(&b)) = (g.index.get(&w[0]), g.index.get(&w[1])) {
            if let Some(e) = g.adj[a].iter().find(|e| e.to == b) {
                if e.stairs_up {
                    n += 1;
                }
            }
        }
    }
    let _ = t;
    n
}

fn count_descents(g: &WalkGraph, path: &[String]) -> u32 {
    let mut n = 0;
    for w in path.windows(2) {
        if let (Some(&a), Some(&b)) = (g.index.get(&w[0]), g.index.get(&w[1])) {
            if let Some(e) = g.adj[a].iter().find(|e| e.to == b) {
                if e.stairs_down {
                    n += 1;
                }
            }
        }
    }
    n
}

/// Точное решение задачи коммивояжёра с возвратом (Хелд–Карп) для небольших m.
/// Путь: склад -> order[0] -> ... -> order[m-1] -> склад.
fn held_karp(from_wh: &[f64], to_wh: &[f64], pair: &[Vec<f64>]) -> Vec<usize> {
    let m = from_wh.len();
    let full = 1usize << m;
    let mut dp = vec![INF; full * m];
    let mut parent = vec![usize::MAX; full * m];
    for i in 0..m {
        if from_wh[i] >= INF / 2.0 {
            continue;
        }
        dp[(1 << i) * m + i] = from_wh[i];
    }
    for mask in 1..full {
        for last in 0..m {
            let cur = dp[mask * m + last];
            if cur >= INF / 2.0 || (mask & (1 << last)) == 0 {
                continue;
            }
            for nxt in 0..m {
                if mask & (1 << nxt) != 0 || pair[last][nxt] >= INF / 2.0 {
                    continue;
                }
                let nm = mask | (1 << nxt);
                let nc = cur + pair[last][nxt];
                if nc < dp[nm * m + nxt] {
                    dp[nm * m + nxt] = nc;
                    parent[nm * m + nxt] = last;
                }
            }
        }
    }
    let mut best = INF;
    let mut best_last = 0usize;
    for last in 0..m {
        let c = dp[(full - 1) * m + last];
        if c >= INF / 2.0 {
            continue;
        }
        let total = c + to_wh[last];
        if total < best {
            best = total;
            best_last = last;
        }
    }
    if best >= INF / 2.0 {
        // Нет полного тура — возвращаем достижимые точки по порядку.
        return (0..m).collect();
    }
    let mut order = vec![0usize; m];
    let mut mask = full - 1;
    let mut cur = best_last;
    for k in (0..m).rev() {
        order[k] = cur;
        let p = parent[mask * m + cur];
        mask &= !(1 << cur);
        if k > 0 && p != usize::MAX {
            cur = p;
        }
    }
    order
}

/// Эвристика для большого числа точек: ближайший сосед + 2-opt + Or-opt.
fn heuristic_order(from_wh: &[f64], to_wh: &[f64], pair: &[Vec<f64>]) -> Vec<usize> {
    let m = from_wh.len();
    let mut visited = vec![false; m];
    let mut order: Vec<usize> = Vec::with_capacity(m);
    // Старт — ближайшая к складу достижимая точка.
    let mut cur = (0..m)
        .min_by(|&a, &b| from_wh[a].partial_cmp(&from_wh[b]).unwrap_or(Ordering::Equal))
        .unwrap_or(0);
    visited[cur] = true;
    order.push(cur);
    while order.len() < m {
        let next = (0..m)
            .filter(|&j| !visited[j])
            .min_by(|&a, &b| pair[cur][a].partial_cmp(&pair[cur][b]).unwrap_or(Ordering::Equal));
        match next {
            Some(n) => {
                if pair[cur][n] >= INF / 2.0 {
                    // Недостижимая точка: добавим в конец, чтобы не потерять.
                    for j in 0..m {
                        if !visited[j] {
                            visited[j] = true;
                            order.push(j);
                        }
                    }
                    break;
                }
                visited[n] = true;
                order.push(n);
                cur = n;
            }
            None => break,
        }
    }
    let cost_of = |o: &[usize]| -> f64 {
        if o.is_empty() {
            return 0.0;
        }
        let mut c = from_wh[o[0]];
        for w in o.windows(2) {
            c += pair[w[0]][w[1]];
        }
        c + to_wh[*o.last().unwrap()]
    };
    // 2-opt: разворот отрезка.
    loop {
        let mut improved = false;
        let base = cost_of(&order);
        'outer: for i in 0..order.len() {
            for j in (i + 1)..order.len() {
                let mut cand = order.clone();
                cand[i..=j].reverse();
                if cost_of(&cand) + 1e-9 < base {
                    order = cand;
                    improved = true;
                    break 'outer;
                }
            }
        }
        if !improved {
            break;
        }
    }
    // Or-opt: перенос одного узла в другую позицию.
    loop {
        let mut improved = false;
        let base = cost_of(&order);
        'outer2: for i in 0..order.len() {
            for j in 0..order.len() {
                if i == j {
                    continue;
                }
                let mut cand = order.clone();
                let v = cand.remove(i);
                cand.insert(j, v);
                if cost_of(&cand) + 1e-9 < base {
                    order = cand;
                    improved = true;
                    break 'outer2;
                }
            }
        }
        if !improved {
            break;
        }
    }
    order
}

/// Вид шага ленты маршрута.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RouteStepKind {
    /// Выход со склада.
    Start,
    /// Подъём по лестнице по пути к остановке.
    StairsUp,
    /// Спуск по лестнице по пути к остановке.
    StairsDown,
    /// Остановка у контейнера.
    Stop,
    /// Возврат на склад.
    Return,
}

/// Шаг ленты маршрута: склад → (лестница) → контейнер → … → склад.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RouteStep {
    pub kind: RouteStepKind,
    /// Номер остановки 1..N; 0 у выхода, лестницы и возврата.
    pub number: u32,
    pub title: String,
    pub detail: String,
    /// Этаж, на котором выполняется шаг (у лестницы — куда ведёт).
    pub level: u8,
    /// Длина перегона, который закрывает шаг: у остановки — путь от предыдущей
    /// остановки (склада) вместе с заходом внутрь контейнера, у возврата — путь
    /// до склада, у выхода и лестницы — 0. Сумма по ленте равна `Route::total_m`
    /// с точностью до округления перегонов до 0,1 м (до 0,05 м на шаг).
    pub meters: f64,
    /// Контейнер остановки; пусто у выхода, лестницы и возврата.
    #[serde(default)]
    pub container_id: String,
}

/// Лента шагов маршрута для человека: «склад → вход → этаж/лестница → контейнер →
/// ячейка → … → возврат». Считается по готовому маршруту, без обращений к графу.
pub fn route_steps(t: &Territory, r: &Route) -> Vec<RouteStep> {
    let wh_label = t
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Warehouse)
        .map(|n| n.label.clone())
        .unwrap_or_else(|| "Склад".to_string());
    let mut steps = Vec::with_capacity(r.stops.len() * 2 + 2);
    let first_m = r.stops.first().map(|s| s.travel_m).unwrap_or(0.0);
    steps.push(RouteStep {
        kind: RouteStepKind::Start,
        number: 0,
        title: format!("Выход: {wh_label}"),
        detail: if r.stops.is_empty() {
            "остановок нет".to_string()
        } else {
            format!("до первой остановки {:.0} м", first_m)
        },
        level: 1,
        meters: 0.0,
        container_id: String::new(),
    });
    let mut number = 0u32;
    for s in &r.stops {
        if s.climbs > 0 {
            steps.push(RouteStep {
                kind: RouteStepKind::StairsUp,
                number: 0,
                title: format!("Лестница: подъём на {} этаж", s.level),
                detail: format!("по пути {:.0} м", s.travel_m),
                level: s.level,
                meters: 0.0,
                container_id: String::new(),
            });
        } else if s.descents > 0 {
            steps.push(RouteStep {
                kind: RouteStepKind::StairsDown,
                number: 0,
                title: format!("Лестница: спуск на {} этаж", s.level),
                detail: format!("по пути {:.0} м", s.travel_m),
                level: s.level,
                meters: 0.0,
                container_id: String::new(),
            });
        }
        number += 1;
        let cells = s
            .cells
            .iter()
            .map(|c| format!("{} — {} рол.", c.code, c.roll_ids.len()))
            .collect::<Vec<_>>()
            .join("; ");
        let mut detail = format!("{} этаж · {:.0} м", s.level, s.travel_m);
        if !cells.is_empty() {
            detail.push_str(" · ");
            detail.push_str(&cells);
        }
        if s.inside_m > 0.0 {
            detail.push_str(&format!(" · внутри {:.0} м", s.inside_m));
        }
        steps.push(RouteStep {
            kind: RouteStepKind::Stop,
            number,
            title: format!("{}. {} ({})", number, s.container_name, s.container_kind),
            detail,
            level: s.level,
            meters: s.travel_m + s.inside_m,
            container_id: s.container_id.clone(),
        });
    }
    let mut back = format!("{:.0} м", r.return_m);
    match (r.return_climbs > 0, r.return_descents > 0) {
        (true, true) => back.push_str(" · лестница: вверх и вниз"),
        (true, false) => back.push_str(" · подъём по лестнице"),
        (false, true) => back.push_str(" · спуск по лестнице"),
        (false, false) => {}
    }
    steps.push(RouteStep {
        kind: RouteStepKind::Return,
        number: 0,
        title: format!("Возврат: {wh_label}"),
        detail: back,
        level: 1,
        meters: r.return_m,
        container_id: String::new(),
    });
    steps
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::territory::seed_territory;

    fn roll(id: &str, c: &str, storage: StorageKind, section: u32, level: u8, note: &str) -> (String, Location) {
        (
            id.to_string(),
            Location {
                container: c.to_string(),
                storage,
                section,
                level,
                note: note.to_string(),
            },
        )
    }

    #[test]
    fn steps_start_and_end_at_warehouse() {
        let t = seed_territory();
        let r = build_route(&t, &[roll("A", "К01", StorageKind::Rack, 1, 1, "")]);
        let steps = route_steps(&t, &r);
        assert_eq!(steps.first().map(|s| s.kind), Some(RouteStepKind::Start));
        assert_eq!(steps.last().map(|s| s.kind), Some(RouteStepKind::Return));
        assert!(
            steps.first().unwrap().title.to_lowercase().contains("склад"),
            "{}",
            steps[0].title
        );
        assert!(steps.last().unwrap().meters > 0.0);
    }

    #[test]
    fn steps_number_stops_in_route_order() {
        let t = seed_territory();
        let r = build_route(
            &t,
            &[
                roll("A", "К01", StorageKind::Rack, 1, 1, ""),
                roll("B", "К03", StorageKind::Rack, 1, 1, ""),
            ],
        );
        let steps = route_steps(&t, &r);
        let stops: Vec<_> = steps.iter().filter(|s| s.kind == RouteStepKind::Stop).collect();
        assert_eq!(stops.len(), 2);
        assert_eq!(stops[0].number, 1);
        assert_eq!(stops[1].number, 2);
        assert_eq!(stops[0].container_id, r.stops[0].container_id);
        assert_eq!(stops[1].container_id, r.stops[1].container_id);
        assert!(stops[0].title.starts_with("1. "), "{}", stops[0].title);
        assert!(stops[0].detail.contains("этаж"), "{}", stops[0].detail);
    }

    #[test]
    fn steps_show_stairs_before_upper_floor() {
        let t = seed_territory();
        let r = build_route(&t, &[roll("B", "К05", StorageKind::Rack, 1, 1, "")]);
        assert_eq!(r.stops[0].level, 2, "К05 должен быть на 2 этаже");
        let steps = route_steps(&t, &r);
        let stop_pos = steps
            .iter()
            .position(|s| s.kind == RouteStepKind::Stop)
            .expect("нет остановки");
        let stairs_pos = steps
            .iter()
            .position(|s| s.kind == RouteStepKind::StairsUp)
            .expect("нет шага лестницы");
        assert!(stairs_pos < stop_pos, "лестница должна идти до контейнера");
        assert!(steps[stairs_pos].title.contains("2 этаж"), "{}", steps[stairs_pos].title);
        assert_eq!(steps[stairs_pos].level, 2);
        assert_eq!(steps[stop_pos].level, 2);
    }

    /// QA 0.11.0, Minor m2: метры шагов должны складываться в `total_m`.
    /// Допуск — по 0,05 м на шаг: `travel_m`/`inside_m` округлены до 0,1 м, а
    /// `total_m` считается из неокруглённых сумм (Nit 3 отчёта QA 0.11.1).
    #[test]
    fn steps_meters_add_up_to_total() {
        let t = seed_territory();
        for rolls in [
            vec![roll("A", "К01", StorageKind::Rack, 1, 1, "")],
            vec![roll("B", "К05", StorageKind::Rack, 1, 1, "")],
            vec![
                roll("A", "К01", StorageKind::Rack, 1, 1, ""),
                roll("B", "К05", StorageKind::Rack, 1, 1, ""),
            ],
        ] {
            let r = build_route(&t, &rolls);
            let steps = route_steps(&t, &r);
            let sum: f64 = steps.iter().map(|s| s.meters).sum();
            let tolerance = 0.05 * steps.len() as f64;
            assert!(
                (sum - r.total_m).abs() <= tolerance,
                "сумма шагов {sum:.1} м не равна total_m {:.1} м (шагов {}, допуск {tolerance:.2})",
                r.total_m,
                steps.len()
            );
        }
    }

    /// QA 0.11.0, Minor m3: возврат со второго этажа — спуск, его надо назвать.
    #[test]
    fn steps_describe_return_descent() {
        let t = seed_territory();
        let r = build_route(&t, &[roll("B", "К05", StorageKind::Rack, 1, 1, "")]);
        assert!(r.return_descents > 0, "возврат со 2 этажа должен быть спуском");
        let back = route_steps(&t, &r).pop().expect("нет возврата");
        assert_eq!(back.kind, RouteStepKind::Return);
        assert!(
            back.detail.contains("спуск по лестнице"),
            "в возврате нет спуска: {}",
            back.detail
        );
    }

    #[test]
    fn single_roll_lower_rack() {
        let t = seed_territory();
        let r = build_route(&t, &[roll("A", "К01", StorageKind::Rack, 5, 1, "")]);
        assert_eq!(r.stops.len(), 1);
        assert_eq!(r.unreachable.len(), 0);
        assert!(r.total_m > 0.0);
        // Глубина секции 5: 1.0 + 4*1.5 = 7.0 м, туда-обратно 14 м.
        assert!((r.stops[0].inside_m - 14.0).abs() < 0.01, "inside_m={}", r.stops[0].inside_m);
        assert_eq!(r.stops[0].inside_climbs, 0);
        assert_eq!(r.climbs, 0);
        // Только один вход: путь от здания до E1 и обратно = 2*(45+22) = 134 м.
        assert!((r.outside_m - 134.0).abs() < 0.1, "outside_m={}", r.outside_m);
        assert_eq!(r.return_m, 67.0);
    }

    #[test]
    fn upper_rack_needs_stairs() {
        let t = seed_territory();
        let r = build_route(&t, &[roll("B", "К05", StorageKind::Rack, 1, 1, "")]);
        assert_eq!(r.stops.len(), 1);
        // Подъём и спуск по лестнице по одному разу.
        assert_eq!(r.climbs, 1, "climbs={}", r.climbs);
        assert_eq!(r.descents, 1, "descents={}", r.descents);
        // Секция 1: глубина 1 м, туда-обратно 2 м.
        assert!((r.stops[0].inside_m - 2.0).abs() < 0.01);
    }

    /// Верх полки берётся из контейнера, а не из жёсткой «3»: на контейнере с двумя
    /// полками уровень 2 — верх (лестница на остановке), на четырёх — ещё нет.
    #[test]
    fn stairs_follow_container_shelf_count() {
        let ladders = |shelves: u32, level: u8| -> u32 {
            let mut t = seed_territory();
            for c in t.containers.iter_mut() {
                c.shelves = shelves;
            }
            let r = build_route(&t, &[roll("A", "К01", StorageKind::Rack, 5, level, "")]);
            assert_eq!(r.stops.len(), 1);
            r.stops[0].inside_climbs
        };
        assert_eq!(ladders(2, 2), 1, "shelves=2: уровень 2 это верх");
        assert_eq!(ladders(2, 1), 0, "shelves=2: уровень 1 с земли");
        assert_eq!(ladders(4, 2), 0, "shelves=4: уровень 2 не верх");
        assert_eq!(ladders(4, 4), 1, "shelves=4: уровень 4 это верх");
        assert_eq!(ladders(1, 1), 0, "shelves=1: только нижняя полка");
    }

    #[test]
    fn cells_grouping_and_section_order() {
        let t = seed_territory();
        let rolls = vec![
            roll("A1", "К01", StorageKind::Rack, 8, 1, ""),
            roll("A2", "К01", StorageKind::Rack, 2, 1, ""),
            roll("A3", "К01", StorageKind::Rack, 8, 1, ""),
            roll("A4", "К01", StorageKind::Pile, 0, 0, "x"),
        ];
        let r = build_route(&t, &rolls);
        assert_eq!(r.stops.len(), 1);
        let cells = &r.stops[0].cells;
        assert_eq!(cells.len(), 3);
        // Ролики одной ячейки объединены в одну остановку.
        let cell8 = cells.iter().find(|c| c.section == 8 && c.note.is_empty()).unwrap();
        assert_eq!(cell8.roll_ids.len(), 2);
        // Ячейки отсортированы по секции: 2 раньше 8.
        let pos2 = cells.iter().position(|c| c.section == 2).unwrap();
        let pos8 = cells.iter().position(|c| c.section == 8).unwrap();
        assert!(pos2 < pos8);
    }

    #[test]
    fn pile_has_no_inside_distance() {
        let t = seed_territory();
        let r = build_route(
            &t,
            &[
                roll("P", "К09", StorageKind::Pile, 0, 0, "у окна"),
                roll("Q", "К09", StorageKind::Pile, 0, 0, "у окна"),
            ],
        );
        assert_eq!(r.stops.len(), 1);
        assert_eq!(r.stops[0].inside_m, 0.0);
        assert_eq!(r.stops[0].cells.len(), 1);
        assert!(r.stops[0].cells[0].code.contains("куча"));
    }

    #[test]
    fn closes_edge_makes_unreachable() {
        let mut t = seed_territory();
        // Закроем все пути к зданию.
        for e in t.edges.iter_mut() {
            if e.a == "W" || e.b == "W" {
                e.closed = true;
            }
        }
        let r = build_route(&t, &[roll("A", "К01", StorageKind::Rack, 1, 1, "")]);
        assert_eq!(r.stops.len(), 0);
        assert_eq!(r.unreachable, vec!["A".to_string()]);
    }

    #[test]
    fn closed_path_reroutes() {
        let mut t = seed_territory();
        // Прямой путь от здания к главной развилке закрыт; объезд через J2 должен существовать.
        for e in t.edges.iter_mut() {
            if e.id == "e1" {
                e.closed = true;
            }
        }
        let r = build_route(&t, &[roll("A", "К01", StorageKind::Rack, 1, 1, "")]);
        assert_eq!(r.stops.len(), 1);
        assert_eq!(r.unreachable.len(), 0);
    }

    #[test]
    fn map_path_starts_at_warehouse_and_returns() {
        let t = seed_territory();
        let r = build_route(&t, &[roll("A", "К01", StorageKind::Rack, 1, 1, "")]);
        assert!(r.map_path.len() >= 3, "путь: {:?}", r.map_path);
        assert_eq!(r.map_path.first().unwrap(), "W");
        assert_eq!(r.map_path.last().unwrap(), "W");
        assert!(r.map_path.iter().any(|n| n == "E1"));
        for w in r.map_path.windows(2) {
            let joined = t
                .edges
                .iter()
                .any(|e| (e.a == w[0] && e.b == w[1]) || (e.a == w[1] && e.b == w[0]));
            assert!(joined, "в пути нет ребра {} — {}", w[0], w[1]);
        }
    }

    #[test]
    fn route_uses_edited_distance() {
        let mut t = seed_territory();
        let r1 = build_route(&t, &[roll("A", "К01", StorageKind::Rack, 1, 1, "")]);
        assert!(t.set_warehouse_distance_m("К01", 30.0));
        let r2 = build_route(&t, &[roll("A", "К01", StorageKind::Rack, 1, 1, "")]);
        assert!(
            r2.outside_m < r1.outside_m,
            "путь до К01 не изменился: {} -> {}",
            r1.outside_m,
            r2.outside_m
        );
        // Значения вводятся в метрах от склада — проверяем по остановке.
        assert!((r2.stops[0].travel_m - 30.0).abs() < 0.5, "до К01 {:?}", r2.stops[0].travel_m);
    }

    #[test]
    fn route_entry_follows_moved_container() {
        let mut t = seed_territory();
        t.set_container_position("К02", 150.0, 30.0);
        let r = build_route(&t, &[roll("A", "К02", StorageKind::Rack, 1, 1, "")]);
        assert_eq!(r.stops.len(), 1);
        let entry = r.stops[0].entrance_node.clone();
        let node = t.nodes.iter().find(|n| n.id == entry).expect("узел входа");
        let c = t.container("К02").unwrap();
        // Вход переехал вместе с контейнером: маршрут привязан к контейнеру, а не к точке.
        assert!((node.x - (c.x + c.w / 2.0)).abs() < 1e-9);
        assert!((node.y - (c.y + c.h)).abs() < 1e-9);
        assert!(r.unreachable.is_empty());
    }

    #[test]
    fn tour_visits_all_and_returns() {
        let t = seed_territory();
        let rolls = vec![
            roll("1", "К01", StorageKind::Rack, 1, 1, ""),
            roll("2", "К02", StorageKind::Rack, 1, 1, ""),
            roll("3", "К03", StorageKind::Rack, 1, 1, ""),
            roll("4", "К04", StorageKind::Rack, 1, 1, ""),
            roll("5", "К05", StorageKind::Rack, 1, 1, ""),
            roll("6", "К06", StorageKind::Rack, 1, 1, ""),
            roll("7", "К07", StorageKind::Rack, 1, 1, ""),
            roll("8", "К08", StorageKind::Rack, 1, 1, ""),
            roll("9", "К09", StorageKind::Pile, 0, 0, ""),
            roll("10", "К10", StorageKind::Rack, 1, 1, ""),
        ];
        let r = build_route(&t, &rolls);
        assert_eq!(r.stops.len(), 10);
        assert_eq!(r.unreachable.len(), 0);
        assert_eq!(r.total_rolls, 10);
        let mut ids: Vec<String> = r.stops.iter().flat_map(|s| s.roll_ids.clone()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 10);
        let mut cs = r.containers.clone();
        cs.sort();
        cs.dedup();
        assert_eq!(cs.len(), 10);
        assert!(r.total_m > 0.0);
        assert!(r.minutes > 0.0);
        assert_eq!(r.stops[0].order, 1);
    }

    #[test]
    fn exact_matches_bruteforce_for_small_set() {
        let t = seed_territory();
        let ids = ["К01", "К02", "К05", "К09", "К10"];
        let rolls: Vec<(String, Location)> = ids
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let (st, sec, lvl, note) = if *c == "К09" {
                    (StorageKind::Pile, 0, 0, "")
                } else {
                    (StorageKind::Rack, 1, 1, "")
                };
                roll(&format!("R{}", i), c, st, sec, lvl, note)
            })
            .collect();
        let r = build_route(&t, &rolls);
        assert_eq!(r.stops.len(), 5);
        assert!(r.order_optimized_by.contains("Хелда"));
        let g = WalkGraph::build(&t);
        let wh = g.index["W"];
        let node_of = |c: &str| g.index[&t.container(c).unwrap().entrance_node];
        let d_wh = g.dijkstra(&t, wh);
        let mut dij = std::collections::HashMap::new();
        for c in &ids {
            dij.insert(*c, g.dijkstra(&t, node_of(c)));
        }
        let cost_of = |p: &[usize]| -> f64 {
            let mut c = d_wh.0[node_of(ids[p[0]])];
            for w in p.windows(2) {
                c += dij[ids[w[0]]].0[node_of(ids[w[1]])];
            }
            c + dij[ids[*p.last().unwrap()]].0[wh]
        };
        fn perms(n: usize, f: &mut dyn FnMut(&[usize])) {
            fn rec(cur: &mut Vec<usize>, n: usize, f: &mut dyn FnMut(&[usize])) {
                if cur.len() == n {
                    f(cur);
                    return;
                }
                for i in 0..n {
                    if !cur.contains(&i) {
                        cur.push(i);
                        rec(cur, n, f);
                        cur.pop();
                    }
                }
            }
            rec(&mut Vec::new(), n, f);
        }
        let mut best = f64::MAX;
        perms(5, &mut |p| {
            let c = cost_of(p);
            if c < best {
                best = c;
            }
        });
        // inside_m вычитаем: у всех секция 1, глубина 1 м -> 2 м на точку = 10 м.
        let exact_outside_cost = r.cost - r.inside_m;
        assert!(
            (exact_outside_cost - best).abs() < 0.5,
            "route cost={} brute={}",
            exact_outside_cost,
            best
        );
    }

    #[test]
    fn heuristic_order_for_many_points_is_valid_permutation() {
        let m = 20;
        let mut from = vec![0.0; m];
        let mut to = vec![0.0; m];
        let mut pair = vec![vec![crate::route::INF; m]; m];
        for i in 0..m {
            from[i] = (i as f64) + 1.0;
            to[i] = (i as f64) * 0.5 + 1.0;
            for j in 0..m {
                if i != j {
                    pair[i][j] = ((i as f64 - j as f64).abs()) + 1.0;
                }
            }
        }
        let order = heuristic_order(&from, &to, &pair);
        let mut sorted = order.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(order.len(), m);
        assert_eq!(sorted.len(), m);
    }

    #[test]
    fn empty_rolls_returns_empty_route() {
        let t = seed_territory();
        let r = build_route(&t, &[]);
        assert!(r.stops.is_empty());
        assert_eq!(r.total_m, 0.0);
    }
}

