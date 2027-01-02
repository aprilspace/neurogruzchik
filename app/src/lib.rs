//! «Нейрогрузчик» - Android-приложение на Rust + Slint (без Kotlin/Java/JNI).
//! Контроллер: связывает UI (ui/app.slint) с ядром neurocore (SQLite, маршруты, задания).
// На хосте собирается только библиотека тестов: android-only код (JNI-мост, камера,
// запрос разрешений) в ней не вызывается, и предупреждения о мёртвом коде ничего не
// сообщают о продукте. В сборке для Android предупреждения остаются включёнными.
#![cfg_attr(not(target_os = "android"), allow(dead_code))]

slint::include_modules!();

mod android_glue;
mod barcode_scan;
#[cfg(target_os = "android")]
mod camera;
mod cloud_ocr;
mod google_ocr;
mod dataset;
mod image_ops;
mod ocr;
mod ocr_ort;
pub mod ocr_port;
mod photo;
mod refresh_sig;
mod scanner;

/// Помощники тестов, общие для модулей: проверка проводки по телу функции.
#[cfg(test)]
pub(crate) mod test_util {
    /// Тело блока по заголовку: до парной закрывающей скобки.
    pub fn body_of<'a>(src: &'a str, header: &str) -> &'a str {
        let start = src
            .find(header)
            .unwrap_or_else(|| panic!("нет блока: {header}"))
            + header.len();
        let mut depth = 1usize;
        for (i, ch) in src[start..].char_indices() {
            match ch {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return &src[start..start + i];
                    }
                }
                _ => {}
            }
        }
        panic!("блок не закрыт: {header}")
    }
}

use neurocore::model::*;
use neurocore::route::{self, Route};
use neurocore::{validate_location, Board, CollectedUndo, Storage, TakeUndo, UndoStack};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

/// Ключ черновика распознанной этикетки в базе (восстановление после сбоя).
const SCAN_DRAFT_KEY: &str = "scan_draft";

/// Номера экранов `app/ui/app.slint`. Один номер — один экран: 14 был занят дважды
/// (вопрос про Google и редактор схемы), из-за чего первый запуск открывался в
/// редакторе схемы и вопрос был недоступен.
const SCREEN_ASK_GOOGLE: i32 = 16;
const SCREEN_MAP_EDIT: i32 = 14;

/// Откуда построен текущий маршрут: нужен, чтобы пересобрать его после
/// перетаскивания контейнера и правки расстояний.
#[derive(Clone)]
enum RouteSrc {
    None,
    Task(String),
    Rolls(Vec<String>),
}

struct AppState {
    board: Board,
    storage: Storage,
    selected: BTreeSet<String>,
    detail_id: String,
    task_id: String,
    route: Option<Route>,
    route_src: RouteSrc,
    route_back_screen: i32,
    anim_t: f64,
    /// Этаж, на который карту перевела анимация (0 — ещё не переводила).
    anim_floor_auto: i32,
    search: String,
    task_search: String,
    task_only_incomplete: bool,
    expert: bool,
    picker_mode: i32,
    picker_step: i32,
    picker_group: String,
    picker_container_id: String,
    picker_section: u32,
    picker_level: u8,
    picker_note: String,
    picker_back_screen: i32,
    browse_container_id: String,
    browse_section: u32,
    browse_level: u8,
    map_floor: i32,
    map_edit: bool,
    map_lock: Option<MapView>,
    detail_back_screen: i32,
    container_back_screen: i32,
    edges_back_screen: i32,
    confirm_delete_until: Option<i64>,
    confirm_finish_until: Option<i64>,
    confirm_reset_until: Option<i64>,
    confirm_schema_until: Option<i64>,
    task_pick_filter: String,
    undos: HashMap<String, TakeUndo>,
    params_selected: BTreeSet<String>,
    bulk_bays: String,
    bulk_shelves: String,
    map_back_screen: i32,
    /// История отмен: стек шагов пользователя (бэклог «Следующие задачи», п. 1).
    undo: UndoStack,
}

impl AppState {
    fn new(db_path: PathBuf) -> AppState {
        let mut storage = match Storage::open(&db_path) {
            Ok(s) => s,
            Err(_) => Storage::open_in_memory().expect("in-memory sqlite"),
        };
        let board = storage.load_board();
        AppState {
            board,
            storage,
            selected: BTreeSet::new(),
            detail_id: String::new(),
            task_id: String::new(),
            route: None,
            route_src: RouteSrc::None,
            route_back_screen: 0,
            anim_t: 0.0,
            anim_floor_auto: 0,
            search: String::new(),
            task_search: String::new(),
            task_only_incomplete: false,
            expert: false,
            picker_mode: 0,
            picker_step: 0,
            picker_group: String::new(),
            picker_container_id: String::new(),
            picker_section: 1,
            picker_level: 1,
            picker_note: String::new(),
            picker_back_screen: 0,
            browse_container_id: String::new(),
            browse_section: 1,
            browse_level: 1,
            map_floor: 1,
            map_edit: false,
            map_lock: None,
            detail_back_screen: 1,
            container_back_screen: 6,
            edges_back_screen: 7,
            confirm_delete_until: None,
            confirm_finish_until: None,
            confirm_reset_until: None,
            confirm_schema_until: None,
            task_pick_filter: String::new(),
            undos: HashMap::new(),
            params_selected: BTreeSet::new(),
            bulk_bays: "3".to_string(),
            bulk_shelves: "3".to_string(),
            map_back_screen: 0,
            undo: UndoStack::default(),
        }
    }

    fn persist(&mut self) {
        let _ = self.storage.save_board(&self.board);
    }

    /// Запомнить перемещение: прежнее место и статус снимаются с доски до шага.
    fn record_move(&mut self, roll_id: &str, from: Location, status: RollStatus) {
        self.undo.record_move(&self.board, roll_id, from, status);
    }

    fn record_take(&mut self, undo: TakeUndo) {
        self.undo.record_take(undo);
    }

    /// Запомнить отметку «собран» в задании: отмена снимет её, статус ролика не тронет.
    fn record_collected(&mut self, task_id: &str, roll_id: &str) {
        self.undo.record_collected(CollectedUndo {
            task_id: task_id.to_string(),
            roll_id: roll_id.to_string(),
        });
    }

    /// Отменить верхний шаг стека. Возвращает подпись отменённого шага.
    fn undo_step(&mut self, now: i64) -> Option<String> {
        let roll = self.undo.top_roll_id().map(str::to_string);
        let label = self.undo.undo(&mut self.board, now)?;
        if let Some(id) = roll {
            // Запись для кнопки «Забрал» больше не актуальна: статус уже вернулся.
            self.undos.remove(&id);
        }
        Some(label)
    }

    /// Сброс истории: загрузка другой базы, импорт, сброс демо-данных.
    fn reset_undo(&mut self) {
        self.undo.clear();
    }

    /// Видимость и подпись кнопки «Отменить».
    fn undo_button(&self) -> (bool, String) {
        match self.undo.top_label() {
            Some(label) => (true, format!("Отменить: {label}")),
            None => (false, "Отменить".to_string()),
        }
    }
}

/// Черновик этикетки: три поля через разделитель (пустой набор не сохраняем).
fn encode_draft(name: &str, color: &str, meters: &str) -> Option<String> {
    let (name, color, meters) = (name.trim(), color.trim(), meters.trim());
    if name.is_empty() && color.is_empty() && meters.is_empty() {
        return None;
    }
    Some(format!("{name}\u{1f}{color}\u{1f}{meters}"))
}

fn decode_draft(raw: &str) -> Option<(String, String, String)> {
    if raw.trim().is_empty() {
        return None;
    }
    let mut parts = raw.split('\u{1f}');
    let name = parts.next().unwrap_or("").trim().to_string();
    let color = parts.next().unwrap_or("").trim().to_string();
    let meters = parts.next().unwrap_or("").trim().to_string();
    if name.is_empty() && color.is_empty() && meters.is_empty() {
        return None;
    }
    Some((name, color, meters))
}

/// Число из поля ввода: пусто — «не менять», нечисловой текст — ошибка для пользователя.
fn parse_limit(raw: &str) -> Result<Option<u32>, String> {
    let t = raw.trim();
    if t.is_empty() {
        return Ok(None);
    }
    t.parse::<u32>()
        .map(Some)
        .map_err(|_| format!("«{t}» — не число. Введите отсеки 1…99 и полки 1…9"))
}

fn place_compact(t: &Territory, loc: &Location) -> String {
    let name = t.container_name(&loc.container);
    match loc.storage {
        StorageKind::Rack => format!("{}/С{:02}/У{:02}", name, loc.section, loc.level),
        StorageKind::Pile => format!("{}/куча", name),
    }
}

/// Сигнатура схемы для кэша расстояний: узлы, рёбра и геометрия контейнеров.
/// Дешевле одного прохода Дейкстры, поэтому считается на каждый пересчёт.
fn territory_signature(t: &Territory) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |v: u64| {
        h ^= v;
        h = h.wrapping_mul(0x100_0000_01b3);
    };
    for n in &t.nodes {
        for b in n.id.as_bytes() {
            mix(u64::from(*b));
        }
        mix(n.x.to_bits());
        mix(n.y.to_bits());
    }
    for e in &t.edges {
        for b in e.a.as_bytes().iter().chain(e.b.as_bytes()) {
            mix(u64::from(*b));
        }
        mix(e.distance_m.to_bits());
        mix(u64::from(e.closed));
    }
    for c in &t.containers {
        for b in c.id.as_bytes().iter().chain(c.entrance_node.as_bytes()) {
            mix(u64::from(*b));
        }
        mix(c.x.to_bits());
        mix(c.y.to_bits());
        mix(u64::from(c.level));
    }
    h
}

fn place_full(t: &Territory, loc: &Location) -> String {
    let name = t.container_name(&loc.container);
    match loc.storage {
        StorageKind::Rack => format!(
            "{} / секция {:02} / уровень {:02}",
            name, loc.section, loc.level
        ),
        StorageKind::Pile => {
            let n = loc.note.trim();
            if n.is_empty() {
                format!("{} / общая куча", name)
            } else {
                format!("{} / общая куча ({})", name, n)
            }
        }
    }
}

fn parse_len(s: &str) -> f64 {
    s.trim()
        .replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(0.0)
}

/// Этаж узла схемы: лестница задаёт его видом узла, вход — этажом контейнера.
fn node_floor(t: &Territory, id: &str) -> u8 {
    match t.nodes.iter().find(|n| n.id == id) {
        Some(n) => match n.kind {
            NodeKind::StairsTop => 2,
            NodeKind::StairsBottom => 1,
            NodeKind::Entrance => t
                .containers
                .iter()
                .find(|c| c.entrance_node == n.id)
                .map(|c| c.level)
                .unwrap_or(1),
            _ => 1,
        },
        None => 1,
    }
}

/// Отрезок анимации: где стоит «человечек», какой отрезок подсвечивать и этажи его концов.
#[derive(Debug, Clone, Copy, PartialEq)]
struct AnimSeg {
    pos: (f64, f64),
    idx: usize,
    frac: f64,
    floor_a: u8,
    floor_b: u8,
}

impl AnimSeg {
    /// Переход по лестнице виден всегда: иначе «человечек» пропадал бы с карты.
    fn visible_on(&self, floor: u8) -> bool {
        self.is_stairs() || self.floor_a == floor || self.floor_b == floor
    }

    fn is_stairs(&self) -> bool {
        self.floor_a != self.floor_b
    }
}

/// Решение шага анимации: (новый этаж, которым ведёт анимация, — перерисовывать ли карту).
/// Карта перерисовывается только когда этаж действительно сменился: иначе она
/// пересобиралась бы на каждом тике.
fn anim_floor_step(want: u8, last_auto: i32, map_floor: i32) -> (i32, bool) {
    match follow_floor(want, last_auto) {
        Some(floor) => (floor, floor != map_floor),
        None => (last_auto, false),
    }
}

/// Этаж, на котором сейчас «человечек»: на лестнице — по пройденной половине,
/// на обычном отрезке — этаж отрезка.
fn anim_floor(seg: &AnimSeg) -> u8 {
    if seg.is_stairs() && seg.frac >= 0.5 {
        seg.floor_b.clamp(1, 2)
    } else {
        seg.floor_a.clamp(1, 2)
    }
}

/// Нужно ли переключать карту на этаж `want`, если анимация уже переключала её на
/// `last_auto`. Ручной выбор этажа живёт до следующей смены этажа в анимации.
fn follow_floor(want: u8, last_auto: i32) -> Option<i32> {
    if i32::from(want) == last_auto {
        None
    } else {
        Some(i32::from(want))
    }
}

/// Отрезок пути по прогрессу анимации `progress` (0..1, зациклено).
fn anim_segment(
    nodes: &[(String, f64, f64)],
    t: &Territory,
    progress: f64,
) -> Option<AnimSeg> {
    if nodes.len() < 2 {
        return None;
    }
    let pts: Vec<(f64, f64)> = nodes.iter().map(|(_, x, y)| (*x, *y)).collect();
    let seg_len = |a: (f64, f64), b: (f64, f64)| ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
    let total: f64 = pts.windows(2).map(|w| seg_len(w[0], w[1])).sum();
    if total <= 0.0 {
        return None;
    }
    let target = progress.rem_euclid(1.0) * total;
    let mut acc = 0.0;
    let mut pos = pts[0];
    let mut idx = 0usize;
    let mut frac = 0.0f64;
    for (i, w) in pts.windows(2).enumerate() {
        let l = seg_len(w[0], w[1]);
        if acc + l >= target {
            let f = if l > 0.0 { (target - acc) / l } else { 0.0 };
            pos = (w[0].0 + (w[1].0 - w[0].0) * f, w[0].1 + (w[1].1 - w[0].1) * f);
            idx = i;
            frac = f;
            break;
        }
        acc += l;
        pos = w[1];
        idx = i;
        frac = 1.0;
    }
    let b = &nodes[(idx + 1).min(nodes.len() - 1)];
    Some(AnimSeg {
        pos,
        idx,
        frac,
        floor_a: node_floor(t, &nodes[idx].0),
        floor_b: node_floor(t, &b.0),
    })
}

/// Строки редактора расстояний: (id, подпись, расстояние, закрыт).
fn edge_rows(t: &Territory) -> Vec<(String, String, String, bool)> {
    t.edges
        .iter()
        .map(|e| {
            let label = |id: &str| {
                t.nodes
                    .iter()
                    .find(|n| n.id == id)
                    .map(|n| n.label.clone())
                    .unwrap_or_else(|| id.to_string())
            };
            (
                e.id.clone(),
                format!(
                    "{} - {} ({})",
                    label(&e.a),
                    label(&e.b),
                    if e.label.is_empty() { e.id.as_str() } else { e.label.as_str() }
                ),
                format!("{}", round1(e.distance_m)),
                e.closed,
            )
        })
        .collect()
}

/// Что делать с маршрутом после правки схемы или расстояний.
#[derive(Debug, PartialEq, Clone, Copy)]
enum RouteAfterEdit {
    Nothing,
    Keep,
    Drop,
}

/// Место ячейки по виду контейнера: у стеллажа отсек и полка важны, у кучи — нет,
/// иначе «Забрать всё» в куче не нашло бы ни одного ролика.
/// Ячейка контейнера с ограничением по его геометрии: отсек и полка не выходят за
/// схему, у кучи — нули. Один источник для интерфейса и для действий «Забрать всё».
fn cell_location_in(c: &Container, section: u32, level: u8) -> Location {
    if c.kind.has_racks() {
        let sec = section.clamp(1, c.bays());
        let lvl = (level as u32).clamp(1, c.shelf_count()) as u8;
        cell_location_for(&c.id, true, sec, lvl)
    } else {
        cell_location_for(&c.id, false, 0, 0)
    }
}

/// Ролики ячейки для списка: тот же признак, что у ядра (`same_cell`), поэтому
/// список и счётчик кнопки не расходятся.
fn cell_rolls(board: &Board, at: &Location) -> Vec<Roll> {
    board
        .rolls
        .iter()
        .filter(|r| neurocore::board::same_cell(&r.location, at))
        .cloned()
        .collect()
}

/// Счётчики «Забрать всё»: у стеллажа — открытые ролики выбранной ячейки, у кучи —
/// всего контейнера. Считает ядро (`Board::rolls_in_cell`), интерфейс только рисует.
fn cell_open_counts(board: &Board, at: &Location) -> (i32, i32) {
    let open = board.rolls_in_cell(at).len() as i32;
    if at.storage == StorageKind::Rack {
        (open, 0)
    } else {
        (0, open)
    }
}

fn cell_location_for(container: &str, rack: bool, section: u32, level: u8) -> Location {
    if rack {
        Location {
            container: container.to_string(),
            storage: StorageKind::Rack,
            section,
            level,
            note: String::new(),
        }
    } else {
        Location {
            container: container.to_string(),
            storage: StorageKind::Pile,
            section: 0,
            level: 0,
            note: String::new(),
        }
    }
}

/// Карту перерисовываем при любом решении, кроме `Drop`: убранный маршрут уже
/// перерисовал `drop_open_route`.
fn map_needs_redraw(verdict: RouteAfterEdit) -> bool {
    verdict != RouteAfterEdit::Drop
}

/// Экран, на котором видна карта: без этого правка расстояний на экране 8
/// пересобирала бы модель карты на каждое нажатие «+»/«−».
fn map_on_screen(screen: i32) -> bool {
    screen == 6 || screen == SCREEN_MAP_EDIT
}

/// Пересобрали — обновить экран, не смогли — убрать, как в `refresh_open_route`,
/// источника нет — не трогать. Пара «маршрута не было, а пересборка удалась» сегодня
/// не возникает (источник живёт вместе с маршрутом), но показать появившийся маршрут
/// правильнее, чем оставить его в состоянии без экрана.
fn route_after_edit(had_route: bool, rebuilt: bool) -> RouteAfterEdit {
    match (had_route, rebuilt) {
        (false, false) => RouteAfterEdit::Nothing,
        (_, true) => RouteAfterEdit::Keep,
        (true, false) => RouteAfterEdit::Drop,
    }
}

/// Экран без маршрута: пустая лента шагов, подпись «Маршрут», без номера задания.
fn cleared_route_view(t: &Territory) -> (Vec<RouteStepRow>, &'static str, &'static str) {
    (route_step_rows(t, None), "Маршрут", "")
}

/// Лента шагов маршрута для экрана: пустая модель, когда маршрута нет.
fn route_step_rows(t: &Territory, r: Option<&Route>) -> Vec<RouteStepRow> {
    let Some(r) = r else {
        return Vec::new();
    };
    route::route_steps(t, r)
        .into_iter()
        .map(|s| {
            let kind = match s.kind {
                route::RouteStepKind::Start => 0,
                route::RouteStepKind::StairsUp => 1,
                route::RouteStepKind::StairsDown => 2,
                route::RouteStepKind::Stop => 3,
                route::RouteStepKind::Return => 4,
            };
            RouteStepRow {
                kind,
                badge: if s.number > 0 {
                    s.number.to_string()
                } else {
                    "•".to_string()
                }
                .into(),
                title: s.title.into(),
                detail: s.detail.into(),
                level: s.level as i32,
                cid: s.container_id.into(),
            }
        })
        .collect()
}

/// Номера остановок для карты: только остановки видимого этажа, с координатами входа.
fn route_stop_badges(t: &Territory, r: &Route, floor: u8) -> Vec<(f64, f64, usize)> {
    r.stops
        .iter()
        .filter(|s| s.level == floor)
        .filter_map(|s| {
            t.nodes
                .iter()
                .find(|n| n.id == s.entrance_node)
                .map(|n| (n.x, n.y, s.order))
        })
        .collect()
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn confirm_armed(until: Option<i64>, now: i64) -> bool {
    until.map(|t| now <= t).unwrap_or(false)
}

fn confirm_expired(until: Option<i64>, now: i64) -> bool {
    until.map(|t| now > t).unwrap_or(false)
}

/// Преобразование логических координат схемы в доли карты и обратно.
#[derive(Clone, Copy)]
struct MapView {
    minx: f64,
    miny: f64,
    k: f64,
    pad: f64,
    vw: f64,
    vh: f64,
}

impl MapView {
    fn sx(&self, x: f64) -> f64 {
        self.pad + (x - self.minx) * self.k
    }
    fn sy(&self, y: f64) -> f64 {
        self.pad + (y - self.miny) * self.k
    }
    fn fx(&self, x: f64) -> f32 {
        (self.sx(x) / self.vw) as f32
    }
    fn fy(&self, y: f64) -> f32 {
        (self.sy(y) / self.vh) as f32
    }
    fn world_x(&self, mx: f64) -> f64 {
        self.minx + (mx * self.vw - self.pad) / self.k
    }
    fn world_y(&self, my: f64) -> f64 {
        self.miny + (my * self.vh - self.pad) / self.k
    }
}

fn map_view(t: &Territory) -> MapView {
    const VW: f64 = 360.0;
    const VH: f64 = 380.0;
    let mut minx = f64::INFINITY;
    let mut maxx = f64::NEG_INFINITY;
    let mut miny = f64::INFINITY;
    let mut maxy = f64::NEG_INFINITY;
    for n in &t.nodes {
        minx = minx.min(n.x);
        maxx = maxx.max(n.x);
        miny = miny.min(n.y);
        maxy = maxy.max(n.y);
    }
    for c in &t.containers {
        minx = minx.min(c.x);
        maxx = maxx.max(c.x + c.w);
        miny = miny.min(c.y);
        maxy = maxy.max(c.y + c.h);
    }
    if !minx.is_finite() {
        minx = 0.0;
        maxx = 200.0;
        miny = 0.0;
        maxy = 200.0;
    }
    let pad = 14.0;
    let spanx = (maxx - minx).max(1.0);
    let spany = (maxy - miny).max(1.0);
    let k = ((VW - 2.0 * pad) / spanx).min((VH - 2.0 * pad) / spany);
    MapView { minx, miny, k, pad, vw: VW, vh: VH }
}

fn fmt_time(ts: i64) -> String {
    if ts <= 0 {
        return "-".to_string();
    }
    let secs = ts;
    let days = secs / 86400;
    let rem = secs % 86400;
    let (h, m) = (rem / 3600, (rem % 3600) / 60);
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if mo <= 2 { y + 1 } else { y };
    format!("{:02}.{:02}.{} {:02}:{:02} UTC", d, mo, y, h, m)
}

/// Группа контейнера для графического выбора места.
fn group_of(c: &Container) -> &'static str {
    match c.kind {
        ContainerKind::Small => "small",
        ContainerKind::Detached => "detached",
        ContainerKind::Regular => {
            if c.level >= 2 {
                "upper"
            } else {
                "lower"
            }
        }
    }
}

struct Controller {
    state: AppState,
    ui: Rc<MainWindow>,
    scanner: scanner::ScannerHub,
    /// Кэш расстояний «склад → контейнер» по сигнатуре схемы (этап A, A22).
    dist_cache: RefCell<Option<(u64, HashMap<String, f64>)>>,
    /// Отложенный пересчёт списка после ввода в поиске (этап A, A21).
    search_timer: RefCell<Option<slint::Timer>>,
    /// Что уже построено и по каким данным (этап A: A20, A23, A4).
    built: RefCell<BuiltSigs>,
    /// Ролик, найденный по штрихкоду с этикетки: кнопка «Открыть ячейку» ведёт к нему.
    scan_code_roll: Option<String>,
}

/// Отпечатки построенных моделей: совпадение отпечатка значит, что перестраивать
/// нечего. `None` — модель ещё не строилась (этап A, A20).
#[derive(Default)]
struct BuiltSigs {
    rolls: refresh_sig::Built,
    rolls_model: Option<Rc<VecModel<RollRow>>>,
    tasks: Option<u64>,
}

impl BuiltSigs {
    fn tasks_needs_build(&self, sig: u64) -> bool {
        self.tasks != Some(sig)
    }

    fn set_tasks(&mut self, sig: u64) {
        self.tasks = Some(sig);
    }
}

impl Controller {
    fn new(ui: MainWindow, db_path: PathBuf) -> Rc<RefCell<Controller>> {
        let data_dir = db_path.parent().map(|p| p.to_path_buf());
        if let Some(dir) = data_dir.as_deref() {
            cloud_ocr::init(dir);
        }
        let scanner = scanner::ScannerHub::new(ui.as_weak());
        let c = Rc::new(RefCell::new(Controller {
            state: AppState::new(db_path),
            ui: Rc::new(ui),
            scanner,
            dist_cache: RefCell::new(None),
            search_timer: RefCell::new(None),
            built: RefCell::new(BuiltSigs::default()),
            scan_code_roll: None,
        }));
        Controller::wire(&c);
        c.borrow().refresh_startup();
        if c.borrow().state.storage.schema_replaced {
            c.borrow().toast(
                "Схема склада обновлена: контейнеры 1–4 в ряд, 5–8 над ними. Проверьте на карте",
            );
        } else if c.borrow().state.storage.schema_migrated {
            c.borrow().toast(
                "Входы контейнеров подтянуты к новым правилам схемы. Проверьте карту и расстояния",
            );
        }
        {
            let settings = c.borrow().state.board.territory.settings.clone();
            if let Some(dir) = data_dir.as_deref() {
                dataset::init(dir, (settings.autotrain_limit_mb.max(0.0) * 1024.0 * 1024.0) as u64);
                dataset::set_autotrain(settings.autotrain);
            }
        }
        // PLAN §4.1: пока выбран Google и входа нет, окно авторизации показывается при
        // каждом запуске. Отказ переключает облако на OCR.space. Если ключей OAuth в
        // сборке нет, вопрос бессмысленен: входить нечем, работаем на OCR.space.
        {
            let cfg = cloud_ocr::config();
            if cfg.google.can_login() && cloud_ocr::should_ask_google(&cfg) {
                c.borrow().ui.set_screen(SCREEN_ASK_GOOGLE);
            }
        }
        c
    }

    /// Итог входа в Google: токены в конфиг, облако на Google, интерфейс обновлён.
    fn apply_login_result(&mut self, result: Result<google_ocr::LoginOk, String>) {
        match result {
            Ok(ok) => {
                let mut cfg = cloud_ocr::config();
                cloud_ocr::apply_login(&mut cfg, &ok);
                cloud_ocr::set_config(cfg);
                self.ui.set_google_error("".into());
                self.refresh_all();
                self.toast("Google: вход выполнен");
            }
            Err(e) => {
                // Текст ошибки уходит на экран входа: в верхней строке под него
                // остаётся 40-140 px, и любое сообщение длиннее ~18 символов
                // обрезается многоточием.
                self.ui
                    .set_google_error(google_ocr::short_login_error(&e).into());
                self.ui.set_screen(SCREEN_ASK_GOOGLE);
                self.toast("Google: вход не выполнен");
                self.refresh_all();
            }
        }
    }

    /// Пересобирает текущий маршрут по сохранённому источнику (задание или отмеченные ролики).
    fn rebuild_route(&mut self) -> bool {
        let src = self.state.route_src.clone();
        let r = match src {
            RouteSrc::Task(t) => self.state.board.route_for_task(&t),
            RouteSrc::Rolls(ids) => Some(self.state.board.route_for_rolls(&ids)),
            RouteSrc::None => return false,
        };
        match r {
            Some(r) => {
                self.state.route = Some(r);
                self.state.anim_floor_auto = 0;
                true
            }
            None => false,
        }
    }

    /// Общая реакция на правку схемы или расстояний: маршрут, карта, экран расстояний.
    /// Возвращает решение по маршруту — им пользуются экраны, которые говорят
    /// пользователю, что стало с маршрутом.
    fn after_territory_change(&mut self) -> RouteAfterEdit {
        let had_route = self.state.route.is_some();
        let rebuilt = self.rebuild_route();
        self.refresh_distances();
        let verdict = route_after_edit(had_route, rebuilt);
        // Список проходов нужен экрану расстояний, где карты нет.
        self.refresh_edges();
        // Карта перерисовывается здесь, а не по месту вызова: правок схемы восемь, и
        // одна из них уже забыла про перерисовку — перетаскивание (QA 0.12.0, раунд 2).
        if map_needs_redraw(verdict) && map_on_screen(self.ui.get_screen()) {
            self.refresh_map();
        }
        if verdict == RouteAfterEdit::Drop {
            self.drop_open_route("Маршрут не построен: схема изменилась");
        } else if verdict == RouteAfterEdit::Keep && self.ui.get_screen() == 5 {
            self.refresh_route();
        }
        verdict
    }

    /// Маршрут пересобрать не удалось: убрать его со всех экранов, как после «Забрал»
    /// последнего ролика. Иначе лента, остановки и линия на карте показывают путь,
    /// которого в схеме уже нет.
    fn drop_open_route(&mut self, why: &str) {
        self.state.route = None;
        self.state.route_src = RouteSrc::None;
        self.state.anim_floor_auto = 0;
        self.ui
            .set_stops(ModelRc::new(VecModel::from(Vec::<StopRow>::new())));
        self.ui
            .set_unreachable(ModelRc::new(VecModel::from(Vec::<TextRow>::new())));
        self.ui.set_route_summary(why.into());
        self.clear_route_ui();
        self.refresh_map();
    }

    /// Точки маршрута (узел + координаты) — для линии, анимации и подписи участка.
    fn route_nodes(&self) -> Vec<(String, f64, f64)> {
        let t = &self.state.board.territory;
        match &self.state.route {
            Some(r) => r
                .map_path
                .iter()
                .filter_map(|id| {
                    t.nodes
                        .iter()
                        .find(|n| &n.id == id)
                        .map(|n| (n.id.clone(), n.x, n.y))
                })
                .collect(),
            None => Vec::new(),
        }
    }

    /// Показ маршрута с начала: прогресс с нуля и этаж снова ведёт анимация.
    /// Прогресс не сбрасывается врозь с памятью этажа: иначе карта остаётся на этаже
    /// прошлого маршрута. Память этажа отдельно сбрасывает `rebuild_route` — там
    /// маршрут пересобирается, а не начинается заново.
    fn restart_anim(&mut self) {
        self.state.anim_t = 0.0;
        self.state.anim_floor_auto = 0;
    }

    /// Карта сама переходит на этаж текущего шага анимации. Ручные кнопки этажа
    /// остаются: выбранный вручную этаж держится, пока анимация не уйдёт на другой.
    /// `true` — этаж сменился и карта уже перерисована вместе с анимацией.
    fn follow_anim_floor(&mut self, seg: Option<&AnimSeg>) -> bool {
        let Some(seg) = seg else {
            return false;
        };
        let (auto, redraw) =
            anim_floor_step(anim_floor(seg), self.state.anim_floor_auto, self.state.map_floor);
        self.state.anim_floor_auto = auto;
        if redraw {
            self.state.map_floor = auto;
            self.refresh_map();
        }
        redraw
    }

    /// Позиция «человечка» на маршруте по готовому отрезку анимации.
    fn refresh_anim(&self, nodes: &[(String, f64, f64)], seg: Option<&AnimSeg>) {
        let ui = &self.ui;
        let t = &self.state.board.territory;
        let Some(seg) = seg else {
            ui.set_anim_label("".into());
            ui.set_anim_seg_cmds("".into());
            ui.set_anim_marker_on(false);
            return;
        };
        let mv = map_view(t);
        ui.set_anim_mx(mv.fx(seg.pos.0));
        ui.set_anim_my(mv.fy(seg.pos.1));
        let floor = self.state.map_floor.clamp(1, 2) as u8;
        // Маркер показывается только на том этаже, где он сейчас: иначе после ручного
        // переключения этажа белая точка висела бы на чужом этаже без линии отрезка.
        ui.set_anim_marker_on(seg.visible_on(floor));
        let a = &nodes[seg.idx];
        let b = &nodes[(seg.idx + 1).min(nodes.len() - 1)];
        ui.set_anim_seg_cmds(
            if seg.visible_on(floor) {
                format!(
                    "M {} {} L {} {}",
                    round1(mv.sx(a.1)),
                    round1(mv.sy(a.2)),
                    round1(mv.sx(b.1)),
                    round1(mv.sy(b.2))
                )
            } else {
                String::new()
            }
            .into(),
        );
        if seg.is_stairs() {
            let pct = self.state.anim_t.rem_euclid(1.0) * 100.0;
            ui.set_anim_label(
                format!(
                    "Анимация: лестница, {} → {} этаж · {pct:.0}% пути",
                    seg.floor_a, seg.floor_b
                )
                .into(),
            );
            return;
        }
        // Подпись берём по сегменту пути, а не по ближайшей координате: входы 1-го
        // и 2-го этажа стоят в одних точках, и «ближайший» узел путал этажи.
        let near_idx = if seg.frac >= 0.5 {
            (seg.idx + 1).min(nodes.len() - 1)
        } else {
            seg.idx
        };
        let near_id = nodes[near_idx].0.clone();
        let label = t
            .nodes
            .iter()
            .find(|n| n.id == near_id)
            .map(|n| {
                if matches!(n.kind, NodeKind::Entrance) {
                    t.containers
                        .iter()
                        .find(|c| c.entrance_node == n.id)
                        .map(|c| format!("у входа: {} ({} этаж)", c.name, c.level))
                        .unwrap_or_else(|| n.label.clone())
                } else {
                    n.label.clone()
                }
            })
            .unwrap_or_default();
        ui.set_anim_label(
            format!(
                "Анимация: {} · {:.0}% пути",
                label,
                self.state.anim_t.rem_euclid(1.0) * 100.0
            )
            .into(),
        );
    }

    /// Экран «Расстояния»: метры от склада до каждого контейнера и лестница.
    fn refresh_distances(&self) {
        let ui = &self.ui;
        let t = &self.state.board.territory;
        // Один проход Дейкстры на всю территорию вместо запроса на каждый контейнер
        // (этап A, A22); кэш по сигнатуре графа снимает пересчёт при неизменной схеме.
        let sig = territory_signature(t);
        let cached = self
            .dist_cache
            .borrow()
            .as_ref()
            .filter(|(s, _)| *s == sig)
            .map(|(_, d)| d.clone());
        let dists = match cached {
            Some(d) => d,
            None => {
                let d = t.warehouse_distances_m();
                *self.dist_cache.borrow_mut() = Some((sig, d.clone()));
                d
            }
        };
        let rows: Vec<DistRow> = t
            .containers
            .iter()
            .map(|c| {
                let d = dists.get(&c.id).copied().unwrap_or(0.0);
                DistRow {
                    id: c.id.clone().into(),
                    title: format!(
                        "{} — {} этаж",
                        c.name,
                        if c.level >= 2 { "2" } else { "1" }
                    )
                    .into(),
                    value: format!("{:.1}", d).into(),
                    hint: if c.level >= 2 {
                        "включая лестницу 1 → 2 этаж".to_string()
                    } else if c.kind != ContainerKind::Regular {
                        "отдельный объект, путь по проходам".to_string()
                    } else {
                        String::new()
                    }
                    .into(),
                }
            })
            .collect();
        ui.set_dist_rows(ModelRc::new(VecModel::from(rows)));
        ui.set_stairs_value(format!("{:.1}", t.stairs_m().unwrap_or(0.0)).into());
        let mut notes: Vec<String> = Vec::new();
        for a in t.containers.iter() {
            for b in t.containers.iter() {
                if a.id < b.id
                    && a.level == b.level
                    && (a.y - b.y).abs() < 0.05
                    && (b.x - (a.x + a.w)).abs() < 0.05
                {
                    if let (Some(da), Some(db)) =
                        (dists.get(&a.id).copied(), dists.get(&b.id).copied())
                    {
                        notes.push(format!("{} → {}: {:.1} м", a.name, b.name, (db - da).abs()));
                    }
                }
            }
        }
        ui.set_distance_note(
            if notes.is_empty() {
                String::new()
            } else {
                format!("Вдоль ряда получилось: {}", notes.join(", "))
            }
            .into(),
        );
    }

    fn toast(&self, msg: &str) {
        self.ui.set_status_line(msg.into());
    }

    fn roll_row(&self, r: &Roll, selected: bool) -> RollRow {
        RollRow {
            id: r.id.clone().into(),
            title: format!("{} - {}", r.id, r.name).into(),
            subtitle: format!(
                "{} | {}",
                place_compact(&self.state.board.territory, &r.location),
                r.status.label()
            )
            .into(),
            selected,
            taken: r.status == RollStatus::Issued,
        }
    }

    /// Место открытой ячейки: контейнер, отсек и полка для стеллажа, контейнер — для
    /// кучи. По нему «Забрать всё» находит ролики (QA-идея из `docs/IDEAS.md`).
    fn cell_location(&self) -> Location {
        let id = self.state.browse_container_id.clone();
        let rack = self
            .state
            .board
            .territory
            .container(&id)
            .map(|c| c.kind.has_racks())
            .unwrap_or(false);
        cell_location_for(&id, rack, self.state.browse_section, self.state.browse_level)
    }

    /// «Забрать всё» в открытой ячейке: шаг отмены на каждый ролик, поэтому «Отменить»
    /// возвращает их по одному, как ручные нажатия.
    fn take_cell_all(&mut self) {
        if self.state.browse_container_id.is_empty() {
            self.toast("Сначала откройте контейнер");
            return;
        }
        let now = neurocore::now_ts();
        let at = self.cell_location();
        let undos = self.state.board.take_cell(&at, now);
        if undos.is_empty() {
            self.toast("В этой ячейке нечего забирать: роликов нет или они уже выданы");
            return;
        }
        let mut ids: Vec<String> = Vec::new();
        for u in undos {
            self.state.record_take(u.clone());
            self.state.undos.insert(u.roll_id.clone(), u.clone());
            ids.push(u.roll_id);
        }
        self.after_change();
        self.toast(&format!(
            "Забрал всё в ячейке: {} (кнопка «Отмена» вернёт по одному)",
            ids.join(", ")
        ));
    }

    fn cell_roll_row(&self, r: &Roll) -> RollRow {
        let len = if r.length_m > 0.0 {
            format!("{} м", round1(r.length_m))
        } else {
            "- м".to_string()
        };
        RollRow {
            id: r.id.clone().into(),
            title: format!("{} - {}", r.id, r.name).into(),
            subtitle: format!("{} | {}", len, r.status.label()).into(),
            selected: false,
            taken: r.status == RollStatus::Issued,
        }
    }

    fn pile_roll_row(&self, r: &Roll) -> RollRow {
        let note = r.location.note.trim();
        let place = if note.is_empty() {
            "общая куча".to_string()
        } else {
            format!("куча: {}", note)
        };
        RollRow {
            id: r.id.clone().into(),
            title: format!("{} - {}", r.id, r.name).into(),
            subtitle: format!("{} | {}", place, r.status.label()).into(),
            selected: false,
            taken: r.status == RollStatus::Issued,
        }
    }

    /// Заполняет UI-свойства схемы контейнера (стеллаж или куча) и выбранной ячейки.
    fn fill_container_ui(&self, container_id: &str, section: u32, level: u8) {
        let ui = &self.ui;
        let board = &self.state.board;
        let c = match board.territory.container(container_id) {
            Some(c) => c,
            None => {
                ui.set_container_title("Контейнер не найден".into());
                ui.set_rack_is_rack(true);
                ui.set_rack_cols(1);
                ui.set_rack_cells(ModelRc::new(VecModel::from(Vec::<RackCell>::new())));
                ui.set_cell_title("".into());
                ui.set_cell_open_count(0);
                ui.set_pile_open_count(0);
                ui.set_cell_rolls(ModelRc::new(VecModel::from(Vec::<RollRow>::new())));
                ui.set_pile_rolls(ModelRc::new(VecModel::from(Vec::<RollRow>::new())));
                ui.set_out_of_range_title("".into());
                ui.set_out_of_range_rolls(ModelRc::new(VecModel::from(Vec::<RollRow>::new())));
                return;
            }
        };
        ui.set_container_title(c.name.clone().into());
        ui.set_rack_is_rack(c.kind.has_racks());
        if c.kind.has_racks() {
            let secs = c.bays();
            let shelves = c.shelf_count();
            let sel_sec = section.clamp(1, secs);
            let sel_lvl = (level as u32).clamp(1, shelves) as u8;
            ui.set_rack_cols(secs as i32);
            let mut cells: Vec<RackCell> = Vec::new();
            for lv in (1..=shelves).rev().map(|l| l as u8) {
                for sec in 1..=secs {
                    let count = board
                        .rolls
                        .iter()
                        .filter(|r| {
                            r.location.container == c.id
                                && r.location.storage == StorageKind::Rack
                                && r.location.section == sec
                                && r.location.level == lv
                        })
                        .count();
                    cells.push(RackCell {
                        section: sec as i32,
                        level: lv as i32,
                        label: format!("С{}", sec).into(),
                        sub: format!("У{}|{}", lv, count).into(),
                        count: count as i32,
                        selected: sec == sel_sec && lv == sel_lvl,
                        empty: count == 0,
                    });
                }
            }
            ui.set_rack_cells(ModelRc::new(VecModel::from(cells)));
            ui.set_cell_title(format!("{} - секция {}, уровень {}", c.name, sel_sec, sel_lvl).into());
            let cell_at = cell_location_in(c, sel_sec, sel_lvl);
            let rows: Vec<RollRow> =
                cell_rolls(board, &cell_at).iter().map(|r| self.cell_roll_row(r)).collect();
            let (cell_open, pile_open) = cell_open_counts(board, &cell_at);
            ui.set_cell_open_count(cell_open);
            ui.set_pile_open_count(pile_open);
            ui.set_cell_rolls(ModelRc::new(VecModel::from(rows)));
            ui.set_pile_rolls(ModelRc::new(VecModel::from(Vec::<RollRow>::new())));
            self.refresh_out_of_range(&c.id);
        } else {
            ui.set_rack_cols(1);
            ui.set_rack_cells(ModelRc::new(VecModel::from(Vec::<RackCell>::new())));
            ui.set_cell_title(format!("{} - общая куча", c.name).into());
            let pile_at = cell_location_in(c, 0, 0);
            let (cell_open, pile_open) = cell_open_counts(board, &pile_at);
            ui.set_cell_open_count(cell_open);
            ui.set_pile_open_count(pile_open);
            ui.set_cell_rolls(ModelRc::new(VecModel::from(Vec::<RollRow>::new())));
            let rows: Vec<RollRow> =
                cell_rolls(board, &pile_at).iter().map(|r| self.pile_roll_row(r)).collect();
            ui.set_pile_rolls(ModelRc::new(VecModel::from(rows)));
            self.refresh_out_of_range(&c.id);
        }
    }

    /// Ролики контейнера, чьи отсек/полка вне настроенных параметров: сетка их не
    /// рисует, поэтому показываем отдельным блоком, иначе они «исчезают» со схемы.
    fn refresh_out_of_range(&self, container_id: &str) {
        let ui = &self.ui;
        let outside = self.state.board.rolls_outside_params(container_id);
        if outside.is_empty() {
            ui.set_out_of_range_title("".into());
            ui.set_out_of_range_rolls(ModelRc::new(VecModel::from(Vec::<RollRow>::new())));
            return;
        }
        let rows: Vec<RollRow> = outside
            .iter()
            .filter_map(|o| self.state.board.roll(&o.roll_id))
            .map(|r| self.cell_roll_row(r))
            .collect();
        ui.set_out_of_range_title(
            format!(
                "Вне настроенных отсеков/полок: {}. Ролики на месте, но в сетку не попадают — увеличьте параметры контейнера или перенесите их.",
                outside.len()
            )
            .into(),
        );
        ui.set_out_of_range_rolls(ModelRc::new(VecModel::from(rows)));
    }

    /// Применяет отсеки/полки к контейнерам (`ids` пуст — все) и сохраняет схему.
    fn apply_container_params(
        &mut self,
        ids: &[String],
        bays: Option<u32>,
        shelves: Option<u32>,
    ) -> bool {
        match self.state.board.set_container_params_undoable(ids, bays, shelves) {
            Ok((0, _)) => {
                self.toast("Не выбран ни один контейнер");
                false
            }
            Ok((n, undo)) => {
                if let Some(u) = undo {
                    self.state.undo.record_container_params(u);
                }
                self.state.persist();
                let mut what = Vec::new();
                if let Some(b) = bays {
                    what.push(format!("отсеков {b}"));
                }
                if let Some(s) = shelves {
                    what.push(format!("полок {s}"));
                }
                let rebuilt = self.rebuild_route();
                if rebuilt && self.state.route.is_some() {
                    self.refresh_route();
                }
                self.refresh_params();
                self.refresh_map();
                if !self.state.browse_container_id.is_empty() {
                    self.refresh_container_view();
                }
                if !self.state.picker_container_id.is_empty() {
                    self.refresh_picker();
                }
                self.toast(&format!(
                    "{} контейнер(ов): {}",
                    n,
                    what.join(", ")
                ));
                true
            }
            Err(e) => {
                self.toast(&e);
                false
            }
        }
    }

    /// Заполняет экран «Отсеки и полки».
    fn refresh_params(&self) {
        let ui = &self.ui;
        let st = &self.state;
        let rows: Vec<ContainerParamRow> = st
            .board
            .territory
            .containers
            .iter()
            .map(|c| ContainerParamRow {
                id: c.id.clone().into(),
                title: c.name.clone().into(),
                sub: if c.kind.has_racks() {
                    format!(
                        "отсеков {} · полок {} · роликов {}",
                        c.bays(),
                        c.shelf_count(),
                        st.board
                            .rolls
                            .iter()
                            .filter(|r| r.location.container == c.id)
                            .count()
                    )
                } else {
                    "общая куча: отсеки и полки не используются".to_string()
                }
                .into(),
                bays: c.bays() as i32,
                shelves: c.shelf_count() as i32,
                selected: st.params_selected.contains(&c.id),
            })
            .collect();
        ui.set_container_params(ModelRc::new(VecModel::from(rows)));
        ui.set_bulk_bays(st.bulk_bays.clone().into());
        ui.set_bulk_shelves(st.bulk_shelves.clone().into());
        ui.set_params_note(
            format!(
                "Выбрано контейнеров: {}. «Применить ко всем» меняет все контейнеры, «к выбранным» — только отмеченные.",
                st.params_selected.len()
            )
            .into(),
        );
    }

    /// Черновик распознанной этикетки: переживает падение/закрытие приложения.
    fn save_scan_draft(&self) {
        let name = self.ui.get_scan_name();
        let color = self.ui.get_scan_color();
        let meters = self.ui.get_scan_meters();
        if let Some(raw) = encode_draft(&name, &color, &meters) {
            let _ = self.state.storage.set_meta(SCAN_DRAFT_KEY, &raw);
        }
    }

    fn load_scan_draft(&self) -> Option<(String, String, String)> {
        decode_draft(&self.state.storage.get_meta(SCAN_DRAFT_KEY)?)
    }

    fn clear_scan_draft(&self) {
        let _ = self.state.storage.set_meta(SCAN_DRAFT_KEY, "");
    }

    fn refresh_picker(&self) {
        let ui = &self.ui;
        let st = &self.state;
        ui.set_picker_mode(st.picker_mode);
        ui.set_picker_step(st.picker_step);
        ui.set_picker_save_label(
            (if st.picker_mode == 0 {
                "Сохранить ролик"
            } else {
                "Переместить сюда"
            })
            .into(),
        );

        let group_defs = [
            ("lower", "Нижний уровень", "без лестницы"),
            ("upper", "Верхний уровень", "только по лестнице"),
            ("small", "Маленький контейнер", "общая куча, без стеллажей"),
            ("detached", "Отдельный контейнер", "стоит отдельно"),
        ];
        let mut groups: Vec<GroupTile> = Vec::new();
        for (gid, title, hint) in group_defs {
            let ids: Vec<&str> = st
                .board
                .territory
                .containers
                .iter()
                .filter(|c| group_of(c) == gid)
                .map(|c| c.name.as_str())
                .collect();
            if ids.is_empty() {
                continue;
            }
            groups.push(GroupTile {
                id: gid.into(),
                title: title.into(),
                subtitle: format!("{} | {}", ids.join(", "), hint).into(),
            });
        }
        ui.set_picker_groups(ModelRc::new(VecModel::from(groups)));

        let conts: Vec<ContainerTile> = st
            .board
            .territory
            .containers
            .iter()
            .filter(|c| group_of(c) == st.picker_group.as_str())
            .map(|c| {
                let cnt = st.board.rolls.iter().filter(|r| r.location.container == c.id).count();
                let info = if c.kind.has_racks() {
                    format!(
                        "роликов: {} | отсеков {} | полок {}",
                        cnt,
                        c.bays(),
                        c.shelf_count()
                    )
                } else {
                    format!("роликов: {} | общая куча", cnt)
                };
                ContainerTile {
                    id: c.id.clone().into(),
                    title: c.name.clone().into(),
                    subtitle: info.into(),
                }
            })
            .collect();
        ui.set_picker_containers(ModelRc::new(VecModel::from(conts)));

        if st.picker_step >= 2 && !st.picker_container_id.is_empty() {
            self.fill_container_ui(&st.picker_container_id, st.picker_section, st.picker_level);
            if let Some(c) = st.board.territory.container(&st.picker_container_id) {
                if c.kind.has_racks() {
                    let secs = c.bays();
                    ui.set_picker_place_summary(
                        format!(
                            "Куда: {} | отсек {} из {} | полка {} из {}",
                            c.name,
                            st.picker_section.clamp(1, secs),
                            secs,
                            (st.picker_level as u32).clamp(1, c.shelf_count()),
                            c.shelf_count()
                        )
                        .into(),
                    );
                } else {
                    let note = ui.get_picker_pile_note().to_string();
                    let note = note.trim();
                    ui.set_picker_place_summary(
                        if note.is_empty() {
                            format!("Куда: {} | общая куча", c.name)
                        } else {
                            format!("Куда: {} | общая куча ({})", c.name, note)
                        }
                        .into(),
                    );
                }
            }
        }
    }

    fn refresh_container_view(&self) {
        self.fill_container_ui(
            &self.state.browse_container_id,
            self.state.browse_section,
            self.state.browse_level,
        );
    }

    /// Подпись об автообучении на экране сканера: в рабочем режиме без цифр,
    /// в режиме эксперта с фактическими затратами (PLAN §3).
    fn refresh_autotrain_note(&self) {
        let st = &self.state.board.territory.settings;
        if !st.autotrain {
            self.ui.set_scan_autotrain_note("".into());
            return;
        }
        let note = dataset::note(self.ui.get_expert(), dataset::tick_cost());
        self.ui.set_scan_autotrain_note(note.into());
    }

    /// Полностью обновляет все данные UI из состояния.
    fn refresh_all(&self) {
        self.refresh_all_inner(true);
    }

    /// Первичное построение (A20): список роликов не строится,
    /// пока не открыт его экран или не выполнено первое действие.
    fn refresh_startup(&self) {
        self.refresh_all_inner(false);
    }

    fn refresh_all_inner(&self, with_rolls: bool) {
        let ui = &self.ui;
        let st = &self.state;
        let b = &st.board;
        self.refresh_distances();

        let (undo_visible, undo_label) = st.undo_button();
        ui.set_undo_visible(undo_visible);
        ui.set_undo_label(undo_label.into());

        ui.set_expert(st.expert);

        let sel = st.selected.len();
        ui.set_selected_count(sel as i32);
        ui.set_sel_task_label(
            if sel > 0 {
                format!("Создать задание из отмеченных ({})", sel)
            } else {
                "Создать задание".to_string()
            }
            .into(),
        );
        ui.set_sel_route_label(
            if sel > 0 {
                format!("Маршрут по отмеченным ({})", sel)
            } else {
                "Маршрут по отмеченным".to_string()
            }
            .into(),
        );

        // Главная.
        let active = b.active_tasks();
        ui.set_home_summary(
            format!(
                "Роликов: {} | Контейнеров: {} | Активных заданий: {}",
                b.rolls.len(),
                b.territory.containers.len(),
                active.len()
            )
            .into(),
        );
        if let Some(t) = active.first() {
            ui.set_home_has_task(true);
            ui.set_home_task_id(t.id.clone().into());
            ui.set_home_task_title(format!("{} - {}", t.id, t.title).into());
            ui.set_home_task_meta(
                format!(
                    "Собрано {} из {} | осталось {}",
                    t.collected_count(),
                    t.items.len(),
                    t.items.len().saturating_sub(t.collected_count())
                )
                .into(),
            );
        } else {
            ui.set_home_has_task(false);
            ui.set_home_task_id("".into());
            ui.set_home_task_title("".into());
            ui.set_home_task_meta("".into());
        }
        ui.set_home_has_route(st.route.is_some());
        if let Some(r) = &st.route {
            ui.set_home_route_label(
                format!(
                    "Продолжить маршрут: {} ост. | ~{:.0} мин",
                    r.stops.len(),
                    r.minutes
                )
                .into(),
            );
        } else {
            ui.set_home_route_label("".into());
        }

        // Список роликов (A23): перестраивается только при изменении
        // данных — фильтра, отметок, роликов или схемы (подпись места берётся из схемы).
        if with_rolls {
            let q = st.search.trim().to_lowercase();
            let tsig = refresh_sig::territory_sig(&b.territory);
            let sig = refresh_sig::rolls_sig(&b.rolls, &st.selected, &q, tsig);
            if self.built.borrow().rolls.needs_build(sig) {
                self.refresh_rolls(&q, sig);
            }
        }

        // Экран заданий: фильтр «только несобранные» и поиск по id/названию.
        // Список перестраивается только при изменении данных или фильтра (A23).
        let tsig = refresh_sig::territory_sig(&b.territory);
        let sig = refresh_sig::tasks_sig(&b.tasks, tsig, &st.task_search, st.task_only_incomplete);
        if self.built.borrow().tasks_needs_build(sig) {
            let shown = b.filter_tasks(&st.task_search, st.task_only_incomplete);
            let mut trows: Vec<TextRow> = Vec::new();
            for t in &shown {
                trows.push(TextRow {
                    id: t.id.clone().into(),
                    title: format!("{} - {}", t.id, t.title).into(),
                    subtitle: {
                        let w = b.task_remaining_weight_kg(&t.id);
                        let weight = if w > 0.0 {
                            format!(" | осталось {} кг", round1(w))
                        } else {
                            String::new()
                        };
                        format!(
                            "{} | собрано {} из {} | создано {}{}",
                            t.status.label(),
                            t.collected_count(),
                            t.items.len(),
                            fmt_time(t.created_at),
                            weight
                        )
                        .into()
                    },
                });
            }
            ui.set_tasks(ModelRc::new(VecModel::from(trows)));
            ui.set_tasks_count(if shown.len() == b.tasks.len() {
                format!("Всего заданий: {}", b.tasks.len()).into()
            } else {
                format!("Показано {} из {}", shown.len(), b.tasks.len()).into()
            });
            self.built.borrow_mut().set_tasks(sig);
        }
        ui.set_tasks_info(
            "Отметьте ролики в списке «Ролики» кнопкой «+» или создайте задание и добавьте ролики прямо в нём кнопкой «+ Добавить ролики в задание». Кнопка «Забрал» отмечает ролик выданным и обновляет прогресс."
                .into(),
        );

        // Карта и рёбра.
        self.refresh_map();

        // Подписи капсулы навигации — настройка «Ещё».
        ui.set_nav_labels(b.territory.settings.nav_labels);
        ui.set_anim(b.territory.settings.anim_clamped() as f32);

        // Настройки (эксперт).
        let s = &b.territory.settings;
        ui.set_settings_speed(format!("{}", round1(s.walk_speed_m_per_min)).into());
        ui.set_settings_climb_penalty(format!("{}", round1(s.climb_penalty_m)).into());
        ui.set_settings_descent_penalty(format!("{}", round1(s.descent_penalty_m)).into());
        ui.set_settings_climb_seconds(format!("{}", round1(s.climb_seconds)).into());
        ui.set_settings_descent_seconds(format!("{}", round1(s.descent_seconds)).into());
        let cloud = cloud_ocr::config();
        let cloud_status = cloud_ocr::status();
        ui.set_cloud_enabled(cloud.enabled);
        ui.set_cloud_label(
            if cloud.enabled { "Облако: включено" } else { "Облако: выключено" }.into(),
        );
        ui.set_cloud_provider_label(format!("Поставщик: {}", cloud.provider.title()).into());
        ui.set_cloud_status_note(cloud_status.settings_note().into());
        ui.set_cloud_google_logged(cloud.google.is_authorized());
        ui.set_cloud_google_label(
            if google_ocr::login_busy() {
                "Вход в Google…"
            } else if cloud.google.is_authorized() {
                "Google: вход выполнен"
            } else {
                "Войти в Google"
            }
            .into(),
        );
        ui.set_autotrain_enabled(s.autotrain);
        ui.set_autotrain_label(
            if s.autotrain { "Автообучение: включено" } else { "Автообучение: выключено" }.into(),
        );
        ui.set_autotrain_limit(format!("{}", round1(s.autotrain_limit_mb)).into());

        // Открытые детали - если есть.
        if !st.detail_id.is_empty() {
            self.refresh_detail();
        }
        if !st.task_id.is_empty() {
            self.refresh_task();
        }
        // Безусловно: при исчезнувшем маршруте ветка `None` очищает ленту шагов
        // и номер задания, иначе экран 5 противоречит подписи «Маршрут не построен».
        self.refresh_route();
        self.refresh_confirm_labels();
    }

    /// Строит модель списка роликов с поиском и запоминает её отпечаток.
    fn refresh_rolls(&self, q: &str, sig: u64) {
        let ui = &self.ui;
        let st = &self.state;
        let b = &st.board;
        // Список роликов (с поиском). Строка «имя контейнера + полное место» считается
        // один раз на место (контейнер, тип хранения, секция, уровень, примечание),
        // а не на каждый ролик (этап A, A21). Ключ обязан включать секцию/уровень/примечание:
        // ролики в одном контейнере стоят в разных секциях, и поиск по ним ищет место.
        type PlaceKey = (String, StorageKind, u32, u8, String);
        let mut place_cache: HashMap<PlaceKey, String> = HashMap::new();
        let mut matches = |r: &Roll| -> bool {
            if q.is_empty() {
                return true;
            }
            if r.id.to_lowercase().contains(q)
                || r.name.to_lowercase().contains(q)
                || r.color.to_lowercase().contains(q)
                || r.batch.to_lowercase().contains(q)
                || r.location.container.to_lowercase().contains(q)
                || r.notes.to_lowercase().contains(q)
            {
                return true;
            }
            let loc = &r.location;
            let place = place_cache
                .entry((
                    loc.container.clone(),
                    loc.storage,
                    loc.section,
                    loc.level,
                    loc.note.clone(),
                ))
                .or_insert_with(|| {
                    format!(
                        "{} {}",
                        b.territory.container_name(&loc.container),
                        place_full(&b.territory, loc)
                    )
                    .to_lowercase()
                });
            place.contains(q)
        };
        let rows: Vec<RollRow> = b
            .rolls
            .iter()
            .filter(|r| matches(r))
            .map(|r| self.roll_row(r, st.selected.contains(&r.id)))
            .collect();
        let shown = rows.len();
        let model = Rc::new(VecModel::from(rows));
        ui.set_rolls(ModelRc::from(
            model.clone() as Rc<dyn slint::Model<Data = RollRow>>
        ));
        ui.set_rolls_info(
            format!(
                "Показано {} из {}. «Забрал» - отметить ролик выданным (кнопка «Отмена» - отменить), «+» - отметить для задания.",
                shown,
                b.rolls.len()
            )
            .into(),
        );

        let mut built = self.built.borrow_mut();
        built.rolls_model = Some(model);
        built.rolls.set(sig);
    }

    /// Обновляет одну строку списка роликов вместо перестроения всего списка (A4):
    /// при 5 тыс. роликов это одна строка вместо 5 тыс. Отпечаток после правки
    /// соответствует построенному, поэтому следующий `refresh_all` список не тронет.
    fn patch_roll_row(&self, roll_id: &str) {
        let model = match self.built.borrow().rolls_model.clone() {
            Some(m) => m,
            None => return,
        };
        let st = &self.state;
        let b = &st.board;
        let row = match b.roll(roll_id) {
            Some(r) => r,
            None => return,
        };
        let q = st.search.trim().to_lowercase();
        // Строка должна остаться в выборке: иначе её место в модели уже неверно.
        let visible = q.is_empty()
            || row.id.to_lowercase().contains(&q)
            || row.name.to_lowercase().contains(&q)
            || row.color.to_lowercase().contains(&q)
            || row.batch.to_lowercase().contains(&q)
            || row.location.container.to_lowercase().contains(&q)
            || row.notes.to_lowercase().contains(&q)
            || place_full(&b.territory, &row.location)
                .to_lowercase()
                .contains(&q);
        if !visible {
            return;
        }
        let new_row = self.roll_row(row, st.selected.contains(roll_id));
        for i in 0..model.row_count() {
            let same = model
                .row_data(i)
                .map(|r| r.id == new_row.id)
                .unwrap_or(false);
            if same {
                model.set_row_data(i, new_row);
                let tsig = refresh_sig::territory_sig(&b.territory);
                let sig = refresh_sig::rolls_sig(&b.rolls, &st.selected, &q, tsig);
                self.built.borrow_mut().rolls.set(sig);
                return;
            }
        }
    }

    fn refresh_map(&self) {
        let ui = &self.ui;
        let t = &self.state.board.territory;
        let floor = self.state.map_floor.clamp(1, 2);
        ui.set_map_floor(floor);
        ui.set_map_edit(self.state.map_edit);
        // Масштабирование схемы в логическое поле 360 x 380; в UI координаты передаются долями.
        const VW: f64 = 360.0;
        const VH: f64 = 380.0;
        let mv = if self.state.map_edit {
            self.state.map_lock.unwrap_or_else(|| map_view(t))
        } else {
            map_view(t)
        };
        let k = mv.k;
        let sx = |x: f64| -> f64 { mv.sx(x) };
        let sy = |y: f64| -> f64 { mv.sy(y) };
        let fx = |x: f64| -> f32 { mv.fx(x) };
        let fy = |y: f64| -> f32 { mv.fy(y) };

        let mut lines: Vec<MapLine> = Vec::new();
        for e in &t.edges {
            let (a, b) = match (
                t.nodes.iter().find(|n| n.id == e.a),
                t.nodes.iter().find(|n| n.id == e.b),
            ) {
                (Some(a), Some(b)) => (a, b),
                _ => continue,
            };
            let kind = if e.closed {
                2
            } else if matches!(a.kind, NodeKind::StairsBottom | NodeKind::StairsTop)
                && matches!(b.kind, NodeKind::StairsBottom | NodeKind::StairsTop)
            {
                1
            } else {
                0
            };
            lines.push(MapLine {
                cmds: format!("M {} {} L {} {}", sx(a.x), sy(a.y), sx(b.x), sy(b.y)).into(),
                kind,
            });
        }
        ui.set_map_lines(ModelRc::new(VecModel::from(lines)));

        let mut boxes: Vec<MapBox> = Vec::new();
        if let Some(w) = t.warehouse_node() {
            boxes.push(MapBox {
                id: "W".into(),
                mx: (sx(w.x) - 18.0) as f32 / VW as f32,
                my: (sy(w.y) - 12.0) as f32 / VH as f32,
                mw: 36.0 / VW as f32,
                mh: 24.0 / VH as f32,
                label: "Склад".into(),
                kind: 4,
                hi: false,
            });
        }
        let route_containers: std::collections::HashSet<String> = self
            .state
            .route
            .as_ref()
            .map(|r| r.stops.iter().map(|s| s.container_id.clone()).collect())
            .unwrap_or_default();
        let mut dots: Vec<MapDot> = Vec::new();
        for n in &t.nodes {
            match n.kind {
                NodeKind::Junction | NodeKind::Entrance | NodeKind::StairsBottom | NodeKind::StairsTop => {
                    dots.push(MapDot {
                        mx: fx(n.x),
                        my: fy(n.y),
                        label: n.label.clone().into(),
                    })
                }
                _ => {}
            }
        }
        ui.set_map_dots(ModelRc::new(VecModel::from(dots)));

        for c in &t.containers {
            let c_floor = if c.level <= 1 { 1 } else { 2 };
            if c_floor != floor {
                continue;
            }
            let kind = match c.kind {
                ContainerKind::Regular if c.level <= 1 => 0,
                ContainerKind::Regular => 1,
                ContainerKind::Small => 2,
                ContainerKind::Detached => 3,
            };
            boxes.push(MapBox {
                id: c.id.clone().into(),
                mx: fx(c.x),
                my: fy(c.y),
                mw: ((c.w * k) / VW) as f32,
                mh: ((c.h * k) / VH) as f32,
                label: c.name.clone().into(),
                kind,
                hi: route_containers.contains(&c.id),
            });
        }
        ui.set_map_boxes(ModelRc::new(VecModel::from(boxes)));

        // Линия маршрута поверх схемы (по узлам map_path) и точка анимации.
        let nodes = self.route_nodes();
        let mut cmds = String::new();
        if nodes.len() >= 2 {
            cmds.push_str(&format!(
                "M {} {}",
                round1(sx(nodes[0].1)),
                round1(sy(nodes[0].2))
            ));
            for n in nodes.iter().skip(1) {
                cmds.push_str(&format!(" L {} {}", round1(sx(n.1)), round1(sy(n.2))));
            }
        }
        ui.set_route_cmds(cmds.into());
        // Номера остановок показываем только на их этаже: входы 1-го и 2-го этажа
        // стоят в одних точках схемы и иначе накладывались бы друг на друга.
        let stops_on_floor: Vec<MapStop> = self
            .state
            .route
            .as_ref()
            .map(|r| {
                route_stop_badges(t, r, floor as u8)
                    .into_iter()
                    .map(|(x, y, order)| MapStop {
                        mx: fx(x),
                        my: fy(y),
                        label: order.to_string().into(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        ui.set_map_stops(ModelRc::new(VecModel::from(stops_on_floor)));
        ui.set_map_floor_text(format!("{floor} этаж").into());
        let seg = anim_segment(&nodes, t, self.state.anim_t);
        self.refresh_anim(&nodes, seg.as_ref());
        ui.set_map_note(
            format!(
                "Показан {} этаж. {} {}",
                floor,
                if t.approx { "СХЕМА ПРИМЕРНАЯ." } else { "" },
                t.note
            )
            .into(),
        );

        self.refresh_edges();
    }

    /// Список проходов: нужен и карте, и редактору расстояний, поэтому обновляется
    /// отдельно от карты — правка расстояний не должна зависеть от того, видна ли карта
    /// (QA 0.12.0 раунд 4, M1).
    fn refresh_edges(&self) {
        let t = &self.state.board.territory;
        let rows: Vec<EdgeRow> = edge_rows(t)
            .into_iter()
            .map(|(id, title, distance, closed)| EdgeRow {
                id: id.into(),
                title: title.into(),
                distance: distance.into(),
                closed,
            })
            .collect();
        self.ui.set_edges(ModelRc::new(VecModel::from(rows)));
    }

    fn refresh_detail(&self) {
        let ui = &self.ui;
        let st = &self.state;
        let r = match st.board.roll(&st.detail_id) {
            Some(r) => r.clone(),
            None => return,
        };
        ui.set_detail_id(r.id.clone().into());
        ui.set_detail_title(format!("{} - {}", r.id, r.name).into());
        ui.set_detail_name(r.name.clone().into());
        ui.set_detail_color(r.color.clone().into());
        ui.set_detail_batch(r.batch.clone().into());
        ui.set_detail_length(
            format!(
                "{}",
                if r.length_m > 0.0 {
                    round1(r.length_m)
                } else {
                    0.0
                }
            )
            .into(),
        );
        ui.set_detail_weight(
            format!(
                "{}",
                if r.weight_kg > 0.0 {
                    round1(r.weight_kg)
                } else {
                    0.0
                }
            )
            .into(),
        );
        ui.set_detail_notes(r.notes.clone().into());
        ui.set_detail_status(format!("Статус: {}", r.status.label()).into());
        ui.set_detail_taken(r.status == RollStatus::Issued);
        ui.set_detail_delete_label(
            if confirm_armed(st.confirm_delete_until, neurocore::now_ts()) {
                "Нажмите ещё раз: удалить".into()
            } else {
                "Удалить ролик".into()
            },
        );

        let t = &st.board.territory;
        let place = match t.container(&r.location.container) {
            Some(c) => {
                if c.kind.has_racks() {
                    format!(
                        "{} | секция {} | уровень {}",
                        c.name,
                        r.location.section.max(1),
                        r.location.level.clamp(1, 3)
                    )
                } else {
                    let note = r.location.note.trim();
                    if note.is_empty() {
                        format!("{} | общая куча", c.name)
                    } else {
                        format!("{} | общая куча ({})", c.name, note)
                    }
                }
            }
            None => format!("Контейнер «{}» не найден на схеме", r.location.container),
        };
        ui.set_detail_place(place.into());

        let mut hrows: Vec<HistRow> = Vec::new();
        for h in st.board.history.iter().rev().filter(|h| h.roll_id == r.id).take(15) {
            let extra = match (&h.from, &h.to) {
                (Some(from), Some(to)) => format!(
                    " : {} -> {}",
                    place_compact(t, from),
                    place_compact(t, to)
                ),
                _ => String::new(),
            };
            hrows.push(HistRow {
                title: format!("{} - {}{}", fmt_time(h.at), h.action, extra).into(),
                subtitle: if h.comment.is_empty() {
                    h.roll_label.clone()
                } else {
                    h.comment.clone()
                }
                .into(),
            });
        }
        ui.set_detail_history(ModelRc::new(VecModel::from(hrows)));
    }

    fn refresh_task(&self) {
        let ui = &self.ui;
        let st = &self.state;
        let t = match st.board.task(&st.task_id) {
            Some(t) => t.clone(),
            None => {
                ui.set_task_title("Задание не найдено".into());
                ui.set_task_summary("".into());
                ui.set_task_done(false);
                ui.set_task_items(ModelRc::new(VecModel::from(Vec::<TaskRow>::new())));
                return;
            }
        };
        ui.set_task_id(t.id.clone().into());
        ui.set_task_title(format!("{} - {}", t.id, t.title).into());
        ui.set_task_done(t.status == TaskStatus::Done);
        let mut summary = format!(
            "Статус: {} | Собрано {} из {}",
            t.status.label(),
            t.collected_count(),
            t.items.len()
        );
        if let Some(f) = t.finished_at {
            summary.push_str(&format!(" | Завершено {}", fmt_time(f)));
        }
        if let Some(r) = st.board.route_for_task(&t.id) {
            if !r.stops.is_empty() {
                summary.push_str(&format!(
                    "\nОсталось обойти: контейнеров {}, ~{:.0} м, ~{:.0} мин, лестниц: подъёмов {}, спусков {}.",
                    r.stops.len(),
                    r.total_m,
                    r.minutes,
                    r.climbs,
                    r.descents
                ));
            }
        }
        ui.set_task_summary(summary.into());

        // Подсказка «следующий шаг» считается в ядре по маршруту задания.
        ui.set_task_next_hint(st.board.next_step_hint(&t.id).into());

        let rows: Vec<TaskRow> = t
            .items
            .iter()
            .map(|it| match st.board.roll(&it.roll_id) {
                Some(r) => TaskRow {
                    id: r.id.clone().into(),
                    title: format!("{} {}", r.id, r.name).into(),
                    subtitle: format!(
                        "{} | {}",
                        place_compact(&st.board.territory, &r.location),
                        if it.collected { "собран" } else { "не собран" }
                    )
                    .into(),
                    taken: r.status == RollStatus::Issued,
                },
                None => TaskRow {
                    id: it.roll_id.clone().into(),
                    title: it.roll_id.clone().into(),
                    subtitle: "нет в базе".into(),
                    taken: false,
                },
            })
            .collect();
        ui.set_task_items(ModelRc::new(VecModel::from(rows)));
        ui.set_task_finish_label(
            if confirm_armed(st.confirm_finish_until, neurocore::now_ts()) {
                "Нажмите ещё раз: завершить".into()
            } else {
                "Завершить задание".into()
            },
        );
    }

    fn refresh_task_pick(&self) {
        let ui = &self.ui;
        let st = &self.state;
        let task = match st.board.task(&st.task_id) {
            Some(t) => t,
            None => {
                ui.set_task_pick_info("Задание не найдено".into());
                ui.set_task_pick_rows(ModelRc::new(VecModel::from(Vec::<TaskPickRow>::new())));
                return;
            }
        };
        let in_task: HashSet<String> = task.items.iter().map(|i| i.roll_id.clone()).collect();
        let q = st.task_pick_filter.trim().to_lowercase();
        let rows: Vec<TaskPickRow> = st
            .board
            .rolls
            .iter()
            .filter(|r| {
                q.is_empty()
                    || r.id.to_lowercase().contains(&q)
                    || r.name.to_lowercase().contains(&q)
                    || r.color.to_lowercase().contains(&q)
                    || r.batch.to_lowercase().contains(&q)
                    || place_full(&st.board.territory, &r.location)
                        .to_lowercase()
                        .contains(&q)
            })
            .map(|r| TaskPickRow {
                id: r.id.clone().into(),
                title: format!("{} - {}", r.id, r.name).into(),
                subtitle: format!(
                    "{} | {} | {}",
                    place_compact(&st.board.territory, &r.location),
                    r.status.label(),
                    if in_task.contains(&r.id) { "в задании" } else { "не в задании" }
                )
                .into(),
                in_task: in_task.contains(&r.id),
            })
            .collect();
        ui.set_task_pick_info(
            format!(
                "Задание {}: в задании {} из {}, показано {}",
                task.id,
                task.items.len(),
                st.board.rolls.len(),
                rows.len()
            )
            .into(),
        );
        ui.set_task_pick_rows(ModelRc::new(VecModel::from(rows)));
    }

    /// Маршрут пропал (выдали последний ролик, импорт, демо, неудача пересборки) —
    /// лента шагов и кнопка «Маршрут на карте» прошлого маршрута не должны оставаться.
    fn clear_route_ui(&self) {
        let (steps, title, task_id) = cleared_route_view(&self.state.board.territory);
        self.ui.set_route_steps(ModelRc::new(VecModel::from(steps)));
        self.ui.set_route_title(title.into());
        self.ui.set_route_task_id(task_id.into());
    }

    fn refresh_route(&self) {
        let ui = &self.ui;
        let st = &self.state;
        let r = match &st.route {
            Some(r) => r,
            None => {
                self.clear_route_ui();
                return;
            }
        };
        let stops: Vec<StopRow> = r
            .stops
            .iter()
            .map(|s| {
                let mut sub = format!(
                    "{} | вход {} | к {} м, внутри {} м",
                    s.container_name, s.entrance_node, s.travel_m, s.inside_m
                );
                if s.inside_climbs > 0 {
                    sub.push_str(" | верхний уровень стеллажа");
                }
                if s.climbs > 0 || s.descents > 0 {
                    sub.push_str(&format!(" | лестница: вверх {}, вниз {}", s.climbs, s.descents));
                }
                if !s.path_nodes.is_empty() {
                    sub.push_str(&format!(" | путь: {}", s.path_nodes.join(" -> ")));
                }
                let cells = s
                    .cells
                    .iter()
                    .map(|c| format!("{}: {}", c.code, c.roll_ids.join(", ")))
                    .collect::<Vec<_>>()
                    .join("   |   ");
                StopRow {
                    order: format!("{}", s.order).into(),
                    title: format!("{} (роликов: {})", s.container_name, s.roll_count).into(),
                    subtitle: sub.into(),
                    cells: cells.into(),
                    cid: s.container_id.clone().into(),
                }
            })
            .collect();
        ui.set_stops(ModelRc::new(VecModel::from(stops)));
        ui.set_route_steps(ModelRc::new(VecModel::from(route_step_rows(
            &st.board.territory,
            Some(r),
        ))));
        // Задание текущего маршрута: кнопка «Маршрут на карте» в окне 5 не должна
        // брать `task_id` последнего открытого задания.
        let route_task = match &st.route_src {
            RouteSrc::Task(t) => t.clone(),
            _ => String::new(),
        };
        ui.set_route_task_id(route_task.into());
        let unreachable: Vec<TextRow> = r
            .unreachable
            .iter()
            .map(|u| TextRow {
                id: u.clone().into(),
                title: u.clone().into(),
                subtitle: "".into(),
            })
            .collect();
        ui.set_unreachable(ModelRc::new(VecModel::from(unreachable)));
        let mut summary = format!(
            "Всего: {} шт | путь {:.0} м (по территории {:.0} м, внутри контейнеров {:.0} м) | ~{:.0} мин\nЛестницы: подъёмов {}, спусков {} | Точек: {}\nОптимизация: {}\nВозврат к складу: {:.0} м (лестниц: вверх {}, вниз {})",
            r.total_rolls,
            r.total_m,
            r.outside_m,
            r.inside_m,
            r.minutes,
            r.climbs,
            r.descents,
            r.stops.len(),
            r.order_optimized_by,
            r.return_m,
            r.return_climbs,
            r.return_descents
        );
        if !r.containers.is_empty() {
            let names: Vec<String> = r
                .containers
                .iter()
                .map(|id| st.board.territory.container_name(id))
                .collect();
            summary.push_str(&format!("\nПорядок контейнеров: {}", names.join(" -> ")));
        }
        ui.set_route_summary(summary.into());
    }

    fn apply_card_fields(&mut self) -> bool {
        let id = self.state.detail_id.clone();
        let name = self.ui.get_detail_name().to_string();
        let color = self.ui.get_detail_color().to_string();
        let batch = self.ui.get_detail_batch().to_string();
        let length = parse_len(&self.ui.get_detail_length().to_string());
        let weight = parse_len(&self.ui.get_detail_weight().to_string());
        let notes = self.ui.get_detail_notes().to_string();
        let now = neurocore::now_ts();
        if let Some(r) = self.state.board.roll_mut(&id) {
            r.name = if name.trim().is_empty() {
                "Без названия".to_string()
            } else {
                name.trim().to_string()
            };
            r.color = color.trim().to_string();
            r.batch = batch.trim().to_string();
            r.length_m = length;
            r.weight_kg = if weight > 0.0 { weight } else { 0.0 };
            r.notes = notes.trim().to_string();
            r.updated_at = now;
            true
        } else {
            false
        }
    }

    fn open_picker(&mut self, mode: i32) {
        let prev_screen = self.ui.get_screen();
        self.state.picker_mode = mode;
        self.state.picker_step = 0;
        self.state.picker_group.clear();
        self.state.picker_container_id.clear();
        self.state.picker_section = 1;
        self.state.picker_level = 1;
        self.state.picker_note.clear();
        self.state.picker_back_screen = prev_screen;
        self.ui.set_picker_pile_note("".into());
        if mode == 0 {
            self.ui.set_picker_field_name("".into());
            self.ui.set_picker_field_color("".into());
            self.ui.set_picker_field_length("".into());
        }
        self.refresh_picker();
        self.ui.set_screen(9);
        self.toast(if mode == 0 {
            "Новый ролик: выберите группу контейнеров"
        } else {
            "Выберите новое место: группа контейнеров"
        });
    }

    fn picker_location(&self) -> Option<Location> {
        let c = self
            .state
            .board
            .territory
            .container(&self.state.picker_container_id)?;
        if c.kind.has_racks() {
            Some(Location {
                container: c.id.clone(),
                storage: StorageKind::Rack,
                section: self.state.picker_section.clamp(1, c.bays()),
                level: (self.state.picker_level as u32).clamp(1, c.shelf_count()) as u8,
                note: String::new(),
            })
        } else {
            Some(Location {
                container: c.id.clone(),
                storage: StorageKind::Pile,
                section: 0,
                level: 0,
                note: self.state.picker_note.trim().to_string(),
            })
        }
    }

    /// После изменения данных: сохранить, обновить все экраны и открытые схемы.
    /// Кнопка «Отменить» в верхней строке: шаг назад по истории.
    fn undo_last(&mut self) {
        let now = neurocore::now_ts();
        match self.state.undo_step(now) {
            Some(label) => {
                self.state.persist();
                self.refresh_all();
                let screen = self.ui.get_screen();
                if screen == 2 {
                    self.refresh_detail();
                }
                if screen == 10 {
                    self.refresh_container_view();
                }
                self.toast(&format!("Отменено: {label}"));
            }
            None => self.toast("Отменять нечего"),
        }
    }

    fn after_change(&mut self) {
        self.state.persist();
        self.refresh_open_route();
        self.refresh_all();
        let screen = self.ui.get_screen();
        if screen == 9 {
            self.refresh_picker();
        }
        if screen == 10 {
            self.refresh_container_view();
        }
        if screen == 11 {
            self.refresh_task_pick();
        }
    }

    /// Пересобрать открытый маршрут после правки роликов или задания: иначе список
    /// остановок и карта показывают путь, которого уже нет (например, после «Забрал»).
    fn refresh_open_route(&mut self) {
        if self.state.route.is_none() {
            return;
        }
        if self.rebuild_route() {
            self.refresh_map();
            if matches!(self.ui.get_screen(), 5 | 6) {
                self.refresh_route();
            }
            return;
        }
        self.drop_open_route("Маршрут не построен: в нём не осталось роликов");
    }

    fn refresh_confirm_labels(&self) {
        let now = neurocore::now_ts();
        let st = &self.state;
        let ui = &self.ui;
        ui.set_detail_delete_label(
            if confirm_armed(st.confirm_delete_until, now) {
                "Нажмите ещё раз: удалить".into()
            } else {
                "Удалить ролик".into()
            },
        );
        ui.set_task_finish_label(
            if confirm_armed(st.confirm_finish_until, now) {
                "Нажмите ещё раз: завершить".into()
            } else {
                "Завершить задание".into()
            },
        );
        ui.set_reset_demo_label(
            if confirm_armed(st.confirm_reset_until, now) {
                "Нажмите ещё раз: сбросить всё".into()
            } else {
                "Сбросить схему и демо-данные".into()
            },
        );
    }

    /// Открывает схему контейнера (экран 10), запоминая экран возврата.
    fn open_container_view(&mut self, bid: &str, from_screen: i32) -> bool {
        if bid == "W" {
            self.toast("Это здание склада - выберите контейнер на схеме");
            return false;
        }
        let kind = match self.state.board.territory.container(bid) {
            Some(c) => c.kind,
            None => {
                self.toast("Контейнер не найден");
                return false;
            }
        };
        self.state.browse_container_id = bid.to_string();
        if kind.has_racks() {
            self.state.browse_section = 1;
            self.state.browse_level = 1;
        } else {
            self.state.browse_section = 0;
            self.state.browse_level = 0;
        }
        self.state.container_back_screen = from_screen;
        self.refresh_container_view();
        self.ui.set_screen(10);
        true
    }

    /// Штрихкод с этикетки: найти ролик по партии или идентификатору и показать место.
    fn show_barcode(&mut self, code: String) {
        let found = neurocore::barcode::lookup(&self.state.board, &code);
        self.ui.set_scan_code(code.clone().into());
        match found.len() {
            1 => {
                let r = found[0];
                let hint = format!("ролик {} — {}", r.name, r.location.code());
                self.scan_code_roll = Some(r.id.clone());
                self.ui.set_scan_code_found(true);
                self.ui.set_scan_code_hint(hint.into());
            }
            0 => {
                self.scan_code_roll = None;
                self.ui.set_scan_code_found(false);
                self.ui.set_scan_code_hint("ролик с таким кодом не найден".into());
            }
            n => {
                self.scan_code_roll = None;
                self.ui.set_scan_code_found(false);
                self.ui
                    .set_scan_code_hint(format!("такой код у {n} роликов — уточните партию").into());
            }
        }
    }

    /// Перейти к ячейке ролика, найденного по штрихкоду.
    fn open_barcode_cell(&mut self) {
        let Some(id) = self.scan_code_roll.clone() else {
            return;
        };
        let Some(roll) = self.state.board.roll(&id) else {
            self.toast("Ролик не найден");
            return;
        };
        let (container, section, level) = (
            roll.location.container.clone(),
            roll.location.section,
            roll.location.level,
        );
        if !self.open_container_view(&container, 12) {
            return;
        }
        let has_racks = self
            .state
            .board
            .territory
            .container(&container)
            .map(|c| c.kind.has_racks())
            .unwrap_or(false);
        if has_racks {
            self.state.browse_section = section;
            self.state.browse_level = level;
            self.refresh_container_view();
        }
    }

    /// Один тап «Забрал» / отмена «Забрал».
    fn take_toggle(&mut self, roll_id: &str) {
        let now = neurocore::now_ts();
        let status = match self.state.board.roll(roll_id) {
            Some(r) => r.status,
            None => {
                self.toast("Ролик не найден");
                return;
            }
        };
        if self.ui.get_screen() == 2 && self.state.detail_id == roll_id {
            // Сохранить введённые, но ещё не сохранённые поля карточки.
            self.apply_card_fields();
        }
        if status == RollStatus::Issued {
            let undo = self.state.undos.get(roll_id).cloned().unwrap_or(TakeUndo {
                roll_id: roll_id.to_string(),
                prev_status: RollStatus::AtPlace,
                task_ids: Vec::new(),
            });
            if self.state.board.undo_take_roll(&undo, now) {
                self.state.undos.remove(roll_id);
                // Шаг уже отменён вручную: со стека он снимается, иначе «Отменить» потратит на него ход.
                self.state.undo.discard(roll_id);
                self.patch_roll_row(roll_id);
                self.after_change();
                self.toast(&format!("Отметка «Забрал» отменена: {}", roll_id));
            } else {
                self.toast("Не удалось отменить отметку");
            }
        } else if let Some(u) = self.state.board.take_roll(roll_id, now) {
            self.state.record_take(u.clone());
            self.state.undos.insert(roll_id.to_string(), u);
            self.patch_roll_row(roll_id);
            self.after_change();
            self.toast(&format!(
                "Забрал {} - выдан, история и задание обновлены (кнопка «Отмена» - отменить)",
                roll_id
            ));
        } else {
            self.toast("Ролик не найден");
        }
    }

    fn wire(c: &Rc<RefCell<Controller>>) {
        let ui = Controller::ui_of(c);

        // История отмен: кнопка в верхней строке (бэклог «Следующие задачи», п. 1).
        {
            let cc = c.clone();
            ui.on_undo(move || {
                cc.borrow_mut().undo_last();
            });
        }

        // Навигация.
        {
            let cc = c.clone();
            ui.on_nav(move |screen| {
                let mut s = cc.borrow_mut();
                let prev = s.ui.get_screen();
                if prev == 12 && screen != 12 {
                    s.scanner.leave();
                }
                if screen == 2 && s.state.detail_id.is_empty() {
                    return;
                }
                if screen == 4 && s.state.task_id.is_empty() {
                    s.ui.set_screen(3);
                    return;
                }
                if screen == 8 && (prev == 6 || prev == 7) {
                    s.state.edges_back_screen = prev;
                }
                if screen != 14 {
                    s.state.map_edit = false;
                    s.state.map_lock = None;
                    s.ui.set_map_edit(false);
                }
                s.state.confirm_delete_until = None;
                s.state.confirm_finish_until = None;
                s.state.confirm_reset_until = None;
                s.refresh_confirm_labels();
                s.ui.set_screen(screen);
                if screen == 6 {
                    s.state.map_back_screen = 0;
                    s.refresh_map();
                }
                if screen == 15 {
                    s.refresh_params();
                }
                if screen == 0 || screen == 1 || screen == 7 {
                    s.refresh_all();
                }
                #[cfg(target_os = "android")]
                schedule_dock_glass(&s.ui.as_weak());
            });
        }

        // Режим Рабочий / Эксперт.
        {
            let cc = c.clone();
            ui.on_set_mode(move |expert| {
                let mut s = cc.borrow_mut();
                s.state.expert = expert;
                if !expert {
                    s.state.map_edit = false;
                    s.state.map_lock = None;
                    s.ui.set_map_edit(false);
                    if s.ui.get_screen() == 14 {
                        s.ui.set_screen(6);
                    }
                }
                s.refresh_all();
                s.toast(if expert {
                    "Режим эксперта включён: настройки и редактор расстояний в «Ещё»"
                } else {
                    "Рабочий режим"
                });
            });
        }

        // Поиск.
        {
            let cc = c.clone();
            ui.on_search_changed(move |t| {
                let mut s = cc.borrow_mut();
                s.state.search = t.to_string();
                // Пересчёт через 120 мс после последнего нажатия: список не строится
                // на каждую букву (этап A, A21).
                let again = cc.clone();
                let timer = slint::Timer::default();
                timer.start(
                    slint::TimerMode::SingleShot,
                    std::time::Duration::from_millis(120),
                    move || {
                        again.borrow().refresh_all();
                    },
                );
                s.search_timer.replace(Some(timer));
            });
        }
        {
            let cc = c.clone();
            ui.on_task_search_changed(move |t| {
                let mut s = cc.borrow_mut();
                s.state.task_search = t.to_string();
                // Тот же приём, что для роликов: пересчёт после паузы, не на каждую букву.
                let again = cc.clone();
                let timer = slint::Timer::default();
                timer.start(
                    slint::TimerMode::SingleShot,
                    std::time::Duration::from_millis(120),
                    move || {
                        again.borrow().refresh_all();
                    },
                );
                s.search_timer.replace(Some(timer));
            });
        }
        {
            let cc = c.clone();
            ui.on_task_filter_toggle(move || {
                let mut s = cc.borrow_mut();
                s.state.task_only_incomplete = !s.state.task_only_incomplete;
                let on = s.state.task_only_incomplete;
                s.ui.set_task_only_incomplete(on);
                drop(s);
                cc.borrow().refresh_all();
            });
        }
        {
            let cc = c.clone();
            ui.on_search_clear(move || {
                let mut s = cc.borrow_mut();
                s.state.search.clear();
                s.ui.set_search_text("".into());
                s.refresh_all();
                s.toast("Поиск сброшен");
            });
        }

        // Открыть ролик.
        {
            let cc = c.clone();
            ui.on_roll_open(move |id| {
                let mut s = cc.borrow_mut();
                let cur = s.ui.get_screen();
                if cur == 1 || cur == 4 || cur == 10 {
                    s.state.detail_back_screen = cur;
                }
                s.state.detail_id = id.to_string();
                if cur == 1 {
                    s.state.task_id.clear();
                }
                s.state.confirm_delete_until = None;
                s.state.confirm_finish_until = None;
                s.state.confirm_reset_until = None;
                s.refresh_confirm_labels();
                s.ui.set_detail_delete_label("Удалить ролик".into());
                s.refresh_detail();
                s.ui.set_screen(2);
            });
        }
        {
            let cc = c.clone();
            ui.on_detail_back(move || {
                let mut s = cc.borrow_mut();
                let back = s.state.detail_back_screen;
                s.state.confirm_delete_until = None;
                s.ui.set_detail_delete_label("Удалить ролик".into());
                s.ui.set_screen(back);
                match back {
                    1 => s.refresh_all(),
                    4 => s.refresh_task(),
                    10 => s.refresh_container_view(),
                    _ => {}
                }
            });
        }

        // ============ Сканер этикетки ============
        {
            let cc = c.clone();
            ui.on_scan_open(move || {
                let s = cc.borrow();
                s.ui.set_screen(12);
                s.scanner.enter();
                match s.load_scan_draft() {
                    Some((name, color, meters)) => {
                        s.ui.set_scan_name(name.into());
                        s.ui.set_scan_color(color.into());
                        s.ui.set_scan_meters(meters.into());
                        s.ui.set_scan_has_result(true);
                        s.ui.set_scan_frozen(true);
                        s.ui.set_scan_user_edited(true);
                        s.ui.set_scan_status(
                            "Черновик этикетки восстановлен — проверьте поля и подтвердите".into(),
                        );
                        s.toast("Поля восстановлены из черновика");
                    }
                    None => s.toast(""),
                }
            });
        }
        {
            let cc = c.clone();
            ui.on_scan_close(move || {
                let s = cc.borrow();
                s.scanner.leave();
                s.ui.set_screen(0);
                s.toast("");
            });
        }
        {
            let cc = c.clone();
            ui.on_scan_tick(move || {
                let s = cc.borrow();
                s.scanner.tick();
                s.refresh_autotrain_note();
                s.ui.set_scan_cloud_note(cloud_ocr::status().scanner_note().into());
                s.save_scan_draft();
            });
        }
        {
            let cc = c.clone();
            ui.on_scan_cloud(move || {
                let s = cc.borrow();
                s.scanner.request_cloud_scan();
            });
        }
        {
            let cc = c.clone();
            ui.on_scan_from_photo(move || {
                let s = cc.borrow();
                // Уход с экрана 12: камера и движок освобождаются сразу, а не по простою
                // 12 с (QA M-3).
                s.scanner.leave();
                s.scanner.open_photo_picker();
                s.ui.set_screen(13);
                let (rows, info, _) = scanner::photo_rows();
                s.ui.set_photo_rows(ModelRc::from(Rc::new(VecModel::from(rows))));
                s.ui.set_photos_info(info.into());
            });
        }
        {
            let cc = c.clone();
            ui.on_scan_photo_refresh(move || {
                let s = cc.borrow();
                let (rows, info, _) = scanner::photo_rows();
                s.ui.set_photo_rows(ModelRc::from(Rc::new(VecModel::from(rows))));
                s.ui.set_photos_info(info.into());
            });
        }
        {
            let cc = c.clone();
            ui.on_scan_photo_back(move || {
                let s = cc.borrow();
                s.ui.set_screen(12);
                // Движок собирается, пока камера поднимается: первый кадр не платит за сборку.
                s.scanner.prewarm();
                s.scanner.start_camera(false);
            });
        }
        {
            let cc = c.clone();
            ui.on_scan_photo_open(move |path| {
                let s = cc.borrow();
                s.ui.set_screen(12);
                s.scanner.process_photo(PathBuf::from(path.to_string()));
            });
        }
        {
            let cc = c.clone();
            ui.on_scan_confirm(move || {
                let mut s = cc.borrow_mut();
                let name = s.ui.get_scan_name().trim().to_string();
                if name.is_empty() {
                    s.toast("Укажите название ткани");
                    return;
                }
                let color = s.ui.get_scan_color().trim().to_string();
                let meters = s.ui.get_scan_meters().trim().to_string();
                // Человек подтвердил поля — это разметка для автообучения (A15–A17).
                if s.state.board.territory.settings.autotrain {
                    if let Some(crop) = s.scanner.take_last_crop() {
                        let m = meters.trim().replace(',', ".").parse::<f64>().ok();
                        dataset::record(&crop, &name, &color, m, neurocore::now_ts());
                    }
                }
                s.clear_scan_draft();
                s.scanner.leave();
                s.open_picker(0);
                s.ui.set_picker_field_name(name.into());
                s.ui.set_picker_field_color(color.into());
                s.ui.set_picker_field_length(meters.into());
                s.toast("Проверьте параметры и выберите место ролика");
            });
        }
        {
            let cc = c.clone();
            ui.on_scan_reset(move || {
                let s = cc.borrow();
                s.clear_scan_draft();
                s.scanner.enter();
            });
        }
        {
            let cc = c.clone();
            ui.on_scan_edit_changed(move || {
                let s = cc.borrow();
                if !s.ui.get_scan_user_edited() {
                    s.ui.set_scan_user_edited(true);
                }
                let edited = s.ui.get_scan_user_edited();
                if edited && s.ui.get_screen() == 12 {
                    let has = !s.ui.get_scan_name().trim().is_empty()
                        || !s.ui.get_scan_color().trim().is_empty()
                        || !s.ui.get_scan_meters().trim().is_empty();
                    if has {
                        s.ui.set_scan_has_result(true);
                    }
                }
            });
        }

        // ============ Эксперт: отсеки и полки контейнеров ============
        {
            let cc = c.clone();
            ui.on_params_open(move || {
                let s = cc.borrow();
                s.ui.set_screen(15);
                s.refresh_params();
            });
        }
        {
            let cc = c.clone();
            ui.on_params_back(move || {
                let s = cc.borrow();
                s.ui.set_screen(7);
                s.toast("");
            });
        }
        {
            let cc = c.clone();
            ui.on_params_toggle(move |id| {
                let mut s = cc.borrow_mut();
                let id = id.to_string();
                if !s.state.params_selected.remove(&id) {
                    s.state.params_selected.insert(id);
                }
                s.refresh_params();
            });
        }
        {
            let cc = c.clone();
            ui.on_params_select_all(move || {
                let mut s = cc.borrow_mut();
                s.state.params_selected = s
                    .state
                    .board
                    .territory
                    .containers
                    .iter()
                    .map(|c| c.id.clone())
                    .collect();
                s.refresh_params();
            });
        }
        {
            let cc = c.clone();
            ui.on_params_select_clear(move || {
                let mut s = cc.borrow_mut();
                s.state.params_selected.clear();
                s.refresh_params();
            });
        }
        {
            let cc = c.clone();
            ui.on_params_bays_step(move |id, delta| {
                let mut s = cc.borrow_mut();
                let cur = match s.state.board.territory.container(&id) {
                    Some(c) => c.bays(),
                    None => return,
                };
                let next = (cur as i64 + delta as i64).clamp(1, MAX_BAYS as i64) as u32;
                s.apply_container_params(&[id.to_string()], Some(next), None);
            });
        }
        {
            let cc = c.clone();
            ui.on_params_shelves_step(move |id, delta| {
                let mut s = cc.borrow_mut();
                let cur = match s.state.board.territory.container(&id) {
                    Some(c) => c.shelf_count(),
                    None => return,
                };
                let next = (cur as i64 + delta as i64).clamp(1, MAX_SHELVES as i64) as u32;
                s.apply_container_params(&[id.to_string()], None, Some(next));
            });
        }
        {
            let cc = c.clone();
            ui.on_params_bulk_edit(move |field, value| {
                let mut s = cc.borrow_mut();
                if field.as_str() == "bays" {
                    s.state.bulk_bays = value.to_string();
                } else {
                    s.state.bulk_shelves = value.to_string();
                }
            });
        }
        {
            let cc = c.clone();
            ui.on_params_apply_all(move || {
                let mut s = cc.borrow_mut();
                let (bays, shelves) = match (
                    parse_limit(&s.state.bulk_bays),
                    parse_limit(&s.state.bulk_shelves),
                ) {
                    (Ok(b), Ok(sh)) => (b, sh),
                    (Err(e), _) | (_, Err(e)) => {
                        s.toast(&e);
                        return;
                    }
                };
                if bays.is_none() && shelves.is_none() {
                    s.toast("Введите число отсеков и/или полок (1…99 и 1…9)");
                    return;
                }
                s.apply_container_params(&[], bays, shelves);
            });
        }
        {
            let cc = c.clone();
            ui.on_params_apply_selected(move || {
                let mut s = cc.borrow_mut();
                let (bays, shelves) = match (
                    parse_limit(&s.state.bulk_bays),
                    parse_limit(&s.state.bulk_shelves),
                ) {
                    (Ok(b), Ok(sh)) => (b, sh),
                    (Err(e), _) | (_, Err(e)) => {
                        s.toast(&e);
                        return;
                    }
                };
                if bays.is_none() && shelves.is_none() {
                    s.toast("Введите число отсеков и/или полок (1…99 и 1…9)");
                    return;
                }
                let ids: Vec<String> = s.state.params_selected.iter().cloned().collect();
                if ids.is_empty() {
                    s.toast("Отметьте контейнеры кнопкой «Выбрать»");
                    return;
                }
                s.apply_container_params(&ids, bays, shelves);
            });
        }

        // ============ Маршрут задания сразу на карте ============
        {
            let cc = c.clone();
            ui.on_task_route_map(move |tid| {
                let mut s = cc.borrow_mut();
                let tid = tid.to_string();
                let cur = s.ui.get_screen();
                match s.state.board.route_for_task(&tid) {
                    Some(r) => {
                        s.state.route = Some(r);
                        s.state.route_src = RouteSrc::Task(tid.clone());
                        s.restart_anim();
                        let back = if matches!(cur, 3 | 4 | 5 | 11) { cur } else { 3 };
                        s.state.map_back_screen = back;
                        // `route_back_screen` принадлежит окну 5 и здесь не меняется:
                        // иначе «Назад» в окне 5 ведёт само в себя (тупик).
                        s.ui.set_route_title(format!("Маршрут задания {}: карта", tid).into());
                        s.ui.set_anim_on(true);
                        s.refresh_route();
                        s.refresh_map();
                        s.ui.set_screen(6);
                        s.toast("Маршрут задания на карте: анимация включена, «<» вернёт назад");
                    }
                    None => s.toast("Задание не найдено"),
                }
            });
        }
        {
            let cc = c.clone();
            ui.on_map_back(move || {
                let mut s = cc.borrow_mut();
                let back = s.state.map_back_screen;
                s.state.map_back_screen = 0;
                s.ui.set_screen(back);
                match back {
                    4 => s.refresh_task(),
                    11 => s.refresh_task_pick(),
                    _ => s.refresh_all(),
                }
            });
        }

        // «Забрал» / отмена.
        {
            let cc = c.clone();
            ui.on_roll_take_toggle(move |id| {
                let mut s = cc.borrow_mut();
                s.take_toggle(&id);
            });
        }

        // «Забрать всё» в открытой ячейке.
        {
            let cc = c.clone();
            ui.on_cell_take_all(move || {
                let mut s = cc.borrow_mut();
                s.take_cell_all();
            });
        }

        // Выбор ролика для задания/маршрута.
        {
            let cc = c.clone();
            ui.on_roll_toggle_select(move |id| {
                let mut s = cc.borrow_mut();
                let id = id.to_string();
                if !s.state.selected.remove(&id) {
                    s.state.selected.insert(id);
                }
                s.refresh_all();
            });
        }

        // Снять все отметки.
        {
            let cc = c.clone();
            ui.on_selection_clear(move || {
                let mut s = cc.borrow_mut();
                s.state.selected.clear();
                s.refresh_all();
                s.toast("Отметки роликов сняты");
            });
        }

        // Новый ролик (мастер).
        {
            let cc = c.clone();
            ui.on_picker_new(move || {
                let mut s = cc.borrow_mut();
                s.open_picker(0);
            });
        }

        // Изменить место ролика (мастер).
        {
            let cc = c.clone();
            ui.on_roll_move_open(move || {
                let mut s = cc.borrow_mut();
                if s.state.detail_id.is_empty() {
                    return;
                }
                // Сохраним текущие поля карточки, чтобы не потерять введённое.
                if s.apply_card_fields() {
                    s.state.persist();
                    s.refresh_detail();
                }
                s.open_picker(1);
            });
        }

        // Мастер: выбор группы.
        {
            let cc = c.clone();
            ui.on_picker_group(move |gid| {
                let mut s = cc.borrow_mut();
                s.state.picker_group = gid.to_string();
                s.state.picker_step = 1;
                s.refresh_picker();
            });
        }

        // Мастер: выбор контейнера.
        {
            let cc = c.clone();
            ui.on_picker_container(move |cid| {
                let mut s = cc.borrow_mut();
                let cid = cid.to_string();
                let kind = s.state.board.territory.container(&cid).map(|c| c.kind);
                s.state.picker_container_id = cid;
                match kind {
                    Some(k) if k.has_racks() => {
                        s.state.picker_section = 1;
                        s.state.picker_level = 1;
                    }
                    Some(_) => {
                        s.state.picker_section = 0;
                        s.state.picker_level = 0;
                        s.state.picker_note.clear();
                        s.ui.set_picker_pile_note("".into());
                    }
                    None => {
                        s.toast("Контейнер не найден");
                        return;
                    }
                }
                s.state.picker_step = 2;
                s.refresh_picker();
            });
        }

        // Мастер: выбор ячейки стеллажа.
        {
            let cc = c.clone();
            ui.on_picker_cell(move |sec, lvl| {
                let mut s = cc.borrow_mut();
                let cid = s.state.picker_container_id.clone();
                let (maxs, maxl) = match s.state.board.territory.container(&cid) {
                    Some(c) => (c.bays(), c.shelf_count()),
                    None => return,
                };
                s.state.picker_section = (sec as u32).clamp(1, maxs);
                s.state.picker_level = (lvl as u32).clamp(1, maxl) as u8;
                s.refresh_picker();
            });
        }

        // Мастер: назад на шаг / отмена.
        {
            let cc = c.clone();
            ui.on_picker_back(move || {
                let mut s = cc.borrow_mut();
                if s.state.picker_step > 0 {
                    s.state.picker_step -= 1;
                    s.refresh_picker();
                } else {
                    s.ui.set_screen(s.state.picker_back_screen);
                    s.toast("");
                }
            });
        }
        {
            let cc = c.clone();
            ui.on_picker_cancel(move || {
                let s = cc.borrow();
                s.ui.set_screen(s.state.picker_back_screen);
                s.toast("");
            });
        }

        // Мастер: сохранить ролик / переместить.
        {
            let cc = c.clone();
            ui.on_picker_save(move || {
                let mut s = cc.borrow_mut();
                if s.state.picker_container_id.is_empty() {
                    s.toast("Сначала выберите место на схеме");
                    return;
                }
                s.state.picker_note = s.ui.get_picker_pile_note().to_string();
                let loc = match s.picker_location() {
                    Some(l) => l,
                    None => {
                        s.toast("Контейнер не найден");
                        return;
                    }
                };
                let terr = s.state.board.territory.clone();
                if let Err(e) = validate_location(&terr, &loc) {
                    s.toast(&format!("Ошибка места: {}", e));
                    return;
                }
                let now = neurocore::now_ts();
                if s.state.picker_mode == 0 {
                    let name = s.ui.get_picker_field_name().to_string();
                    if name.trim().is_empty() {
                        s.toast("Укажите название ткани");
                        return;
                    }
                    let color = s.ui.get_picker_field_color().to_string();
                    let length = parse_len(&s.ui.get_picker_field_length().to_string());
                    let roll = Roll {
                        id: String::new(),
                        name: name.trim().to_string(),
                        color: color.trim().to_string(),
                        batch: String::new(),
                        length_m: length,
                        weight_kg: 0.0,
                        location: loc,
                        notes: String::new(),
                        status: RollStatus::AtPlace,
                        created_at: 0,
                        updated_at: 0,
                    };
                    let id = s.state.board.add_roll(roll, now);
                    s.state.detail_id = id.clone();
                    s.state.task_id.clear();
                    s.state.persist();
                    s.refresh_all();
                    s.refresh_detail();
                    s.ui.set_screen(2);
                    s.toast(&format!("Ролик {} добавлен - можно уточнить данные", id));
                } else {
                    let id = s.state.detail_id.clone();
                    let before = s.state.board.roll(&id).map(|r| (r.location.clone(), r.status));
                    match s.state.board.move_roll(&id, loc, "через схему склада", now) {
                        Ok(()) => {
                            if let Some((from, status)) = before {
                                s.state.record_move(&id, from, status);
                            }
                            s.state.persist();
                            s.refresh_all();
                            s.refresh_detail();
                            s.ui.set_screen(2);
                            s.toast("Ролик перемещён в новое место");
                        }
                        Err(e) => s.toast(&format!("Ошибка: {}", e)),
                    }
                }
            });
        }

        // Карта: нажатие на контейнер.
        {
            let cc = c.clone();
            ui.on_map_box_click(move |bid| {
                let mut s = cc.borrow_mut();
                let bid = bid.to_string();
                s.open_container_view(&bid, 6);
            });
        }
        {
            let cc = c.clone();
            ui.on_route_stop_open(move |cid| {
                let mut s = cc.borrow_mut();
                let cid = cid.to_string();
                s.open_container_view(&cid, 5);
            });
        }
        {
            let cc = c.clone();
            ui.on_container_back(move || {
                let s = cc.borrow_mut();
                let back = s.state.container_back_screen;
                s.ui.set_screen(back);
                if back == 5 {
                    s.refresh_route();
                } else if back == 6 {
                    s.refresh_map();
                }
            });
        }

        // Карта: переключение этажа (1 - нижние, 2 - верхние).
        {
            let cc = c.clone();
            ui.on_map_floor_set(move |f| {
                let mut s = cc.borrow_mut();
                s.state.map_floor = if f == 2 { 2 } else { 1 };
                s.refresh_map();
            });
        }

        // Карта: включение/выключение редактора схемы (только режим эксперта).
        {
            let cc = c.clone();
            ui.on_map_edit_toggle(move || {
                let mut s = cc.borrow_mut();
                if !s.state.expert {
                    // Страховка от застревания: экран редактора всегда должен закрываться.
                    if s.ui.get_screen() == SCREEN_MAP_EDIT {
                        s.state.map_edit = false;
                        s.state.map_lock = None;
                        s.ui.set_map_edit(false);
                        s.ui.set_screen(6);
                    }
                    s.toast("Редактор схемы доступен только в режиме эксперта");
                    return;
                }
                if !s.state.map_edit {
                    s.state.map_edit = true;
                    // На время правки фиксируем масштаб карты, чтобы схема не «прыгала» при пересчёте границ.
                    s.state.map_lock = Some(map_view(&s.state.board.territory));
                    s.refresh_map();
                    s.ui.set_map_edit(true);
                    // Отдельный экран вне ScrollView: прокрутка не перехватывает перетаскивание пальцем.
                    s.ui.set_screen(SCREEN_MAP_EDIT);
                    s.toast("Редактор схемы включён: перетаскивайте контейнеры");
                } else {
                    s.state.map_edit = false;
                    s.state.map_lock = None;
                    s.ui.set_map_edit(false);
                    s.refresh_map();
                    s.ui.set_screen(6);
                    s.toast("Редактор схемы выключен");
                }
            });
        }

        // Карта: завершение перетаскивания контейнера (доли карты -> логические координаты).
        {
            let cc = c.clone();
            ui.on_map_box_drag_end(move |id, mx, my| {
                let mut s = cc.borrow_mut();
                if !s.state.expert || !s.state.map_edit {
                    return;
                }
                let id = id.to_string();
                let mv = s
                    .state
                    .map_lock
                    .unwrap_or_else(|| map_view(&s.state.board.territory));
                let nx = round1(mv.world_x(mx as f64));
                let ny = round1(mv.world_y(my as f64));
                if s.state.board.territory.set_container_position(&id, nx, ny) {
                    s.state.persist();
                    let name = s.state.board.territory.container_name(&id);
                    let verdict = s.after_territory_change();
                    if verdict == RouteAfterEdit::Keep && s.state.route.is_some() {
                        s.toast(&format!(
                            "{}: позиция сохранена, маршрут перестроен по новому положению",
                            name
                        ));
                    } else {
                        s.toast(&format!("{}: позиция сохранена (x {}, y {})", name, nx, ny));
                    }
                } else {
                    s.refresh_map();
                }
            });
        }

        // Схема контейнера: выбор ячейки.
        {
            let cc = c.clone();
            ui.on_cell_click(move |sec, lvl| {
                let mut s = cc.borrow_mut();
                let cid = s.state.browse_container_id.clone();
                let (maxs, maxl) = match s.state.board.territory.container(&cid) {
                    Some(c) => (c.bays(), c.shelf_count()),
                    None => return,
                };
                s.state.browse_section = (sec as u32).clamp(1, maxs);
                s.state.browse_level = (lvl as u32).clamp(1, maxl) as u8;
                s.refresh_container_view();
            });
        }

        // Карточка: сохранить поля.
        {
            let cc = c.clone();
            ui.on_roll_save(move || {
                let mut s = cc.borrow_mut();
                if s.apply_card_fields() {
                    s.state.persist();
                    s.refresh_all();
                    s.refresh_detail();
                    s.toast("Изменения сохранены");
                }
            });
        }

        // Карточка: статус (эксперт).
        {
            let cc = c.clone();
            ui.on_roll_set_status(move |idx| {
                let mut s = cc.borrow_mut();
                let id = s.state.detail_id.clone();
                let status = RollStatus::from_index(idx as i64);
                s.apply_card_fields();
                if s.state.board.change_status(&id, status, "из карточки ролика", neurocore::now_ts()) {
                    s.state.persist();
                    s.patch_roll_row(&id);
                    s.refresh_all();
                    s.refresh_detail();
                    s.toast(&format!("Статус: {}", status.label()));
                } else {
                    s.state.persist();
                    s.refresh_all();
                    s.refresh_detail();
                    s.toast("Статус уже установлен");
                }
            });
        }

        // Карточка: удалить ролик (эксперт).
        {
            let cc = c.clone();
            ui.on_roll_delete(move || {
                let mut s = cc.borrow_mut();
                let id = s.state.detail_id.clone();
                if id.is_empty() {
                    return;
                }
                let now = neurocore::now_ts();
                if !confirm_armed(s.state.confirm_delete_until, now) {
                    s.state.confirm_delete_until = Some(now + 6);
                    s.refresh_confirm_labels();
                    s.toast("Нажмите «Удалить ролик» ещё раз в течение 6 секунд для подтверждения");
                    return;
                }
                s.state.confirm_delete_until = None;
                let before = s.state.board.rolls.len();
                s.state.board.rolls.retain(|r| r.id != id);
                if s.state.board.rolls.len() < before {
                    for t in s.state.board.tasks.iter_mut() {
                        t.items.retain(|i| i.roll_id != id);
                    }
                    s.state.selected.remove(&id);
                    s.state.undos.remove(&id);
                    s.state.detail_id.clear();
                    s.state.persist();
                    s.refresh_all();
                    s.ui.set_screen(1);
                    s.toast(&format!("Ролик {} удалён", id));
                }
            });
        }

        // Задание: выбор роликов (экран 11).
        {
            let cc = c.clone();
            ui.on_task_pick_open(move || {
                let mut s = cc.borrow_mut();
                let tid = s.state.task_id.clone();
                if tid.is_empty() {
                    s.toast("Сначала откройте задание");
                    return;
                }
                if s.state.board.task(&tid).map(|t| t.status == TaskStatus::Done).unwrap_or(false) {
                    s.toast("Задание завершено - сначала откройте его снова");
                    return;
                }
                s.state.task_pick_filter.clear();
                s.ui.set_task_pick_search("".into());
                s.state.confirm_finish_until = None;
                s.state.confirm_delete_until = None;
                s.state.confirm_reset_until = None;
                s.refresh_confirm_labels();
                s.refresh_task_pick();
                s.ui.set_screen(11);
            });
        }
        {
            let cc = c.clone();
            ui.on_task_pick_close(move || {
                let s = cc.borrow();
                s.refresh_task();
                s.ui.set_screen(if s.state.task_id.is_empty() { 3 } else { 4 });
            });
        }
        {
            let cc = c.clone();
            ui.on_task_pick_toggle(move |roll_id| {
                let mut s = cc.borrow_mut();
                let tid = s.state.task_id.clone();
                let rid = roll_id.to_string();
                if tid.is_empty() {
                    s.toast("Сначала откройте задание");
                    return;
                }
                if s.state.board.task(&tid).map(|t| t.status == TaskStatus::Done).unwrap_or(false) {
                    s.toast("Задание завершено - сначала откройте его снова");
                    return;
                }
                let in_task = s
                    .state
                    .board
                    .task(&tid)
                    .map(|t| t.items.iter().any(|i| i.roll_id == rid))
                    .unwrap_or(false);
                if in_task {
                    if s.state.board.remove_item_from_task(&tid, &rid) {
                        s.state.persist();
                        s.refresh_all();
                        s.refresh_task();
                        s.refresh_task_pick();
                        s.toast(&format!("Ролик {} убран из задания", rid));
                    }
                } else if s.state.board.add_items_to_task(&tid, &[rid.clone()]) > 0 {
                    s.state.persist();
                    s.refresh_all();
                    s.refresh_task();
                    s.refresh_task_pick();
                    s.toast(&format!("Ролик {} добавлен в задание", rid));
                }
            });
        }
        {
            let cc = c.clone();
            ui.on_task_pick_search_changed(move |t| {
                let mut s = cc.borrow_mut();
                s.state.task_pick_filter = t.to_string();
                s.refresh_task_pick();
            });
        }
        {
            let cc = c.clone();
            ui.on_task_pick_search_clear(move || {
                let mut s = cc.borrow_mut();
                s.state.task_pick_filter.clear();
                s.ui.set_task_pick_search("".into());
                s.refresh_task_pick();
            });
        }

        // Задание: создать.
        {
            let cc = c.clone();
            ui.on_task_new(move || {
                let mut s = cc.borrow_mut();
                let title = s.ui.get_new_task_title().to_string();
                let ids: Vec<String> = s.state.selected.iter().cloned().collect();
                let now = neurocore::now_ts();
                let id = s.state.board.create_task(&title, &ids, now);
                if let Some(t) = s.state.board.task_mut(&id) {
                    t.title = if title.trim().is_empty() {
                        format!("Задание {}", id)
                    } else {
                        title.trim().to_string()
                    };
                }
                s.state.task_id = id.clone();
                s.state.detail_id.clear();
                s.state.selected.clear();
                s.state.task_pick_filter.clear();
                s.ui.set_new_task_title("".into());
                s.ui.set_task_pick_search("".into());
                s.state.persist();
                s.refresh_all();
                s.refresh_task();
                if ids.is_empty() {
                    s.refresh_task_pick();
                    s.ui.set_screen(11);
                    s.toast(&format!("Создано задание {}. Добавьте ролики из списка", id));
                } else {
                    s.ui.set_screen(4);
                    s.toast(&format!("Создано задание {} (роликов: {})", id, ids.len()));
                }
            });
        }

        // Задание: добавить отмеченные в открытое.
        {
            let cc = c.clone();
            ui.on_task_add_selected(move || {
                let mut s = cc.borrow_mut();
                let tid = s.state.task_id.clone();
                if tid.is_empty() {
                    s.toast("Сначала откройте задание, затем добавляйте ролики");
                    return;
                }
                if s.state.board.task(&tid).map(|t| t.status == TaskStatus::Done).unwrap_or(false) {
                    s.toast("Задание завершено - сначала откройте его снова");
                    return;
                }
                let ids: Vec<String> = s.state.selected.iter().cloned().collect();
                if ids.is_empty() {
                    s.toast("Сначала отметьте ролики на экране «Ролики» кнопкой «+»");
                    return;
                }
                let added = s.state.board.add_items_to_task(&tid, &ids);
                if added > 0 {
                    s.state.selected.clear();
                    s.state.persist();
                    s.refresh_all();
                    s.refresh_task();
                    s.toast(&format!("Добавлено роликов: {}", added));
                } else {
                    s.toast("Отмеченные ролики уже есть в задании");
                }
            });
        }

        // Задание: открыть.
        {
            let cc = c.clone();
            ui.on_task_open(move |id| {
                let mut s = cc.borrow_mut();
                s.state.confirm_delete_until = None;
                s.state.confirm_finish_until = None;
                s.state.confirm_reset_until = None;
                s.state.task_id = id.to_string();
                s.state.detail_id.clear();
                s.refresh_task();
                s.refresh_confirm_labels();
                s.ui.set_screen(4);
            });
        }

        // Задание: завершить.
        {
            let cc = c.clone();
            ui.on_task_finish(move |id| {
                let mut s = cc.borrow_mut();
                let id = if id.is_empty() { s.state.task_id.clone() } else { id.to_string() };
                let now = neurocore::now_ts();
                if !confirm_armed(s.state.confirm_finish_until, now) {
                    s.state.confirm_finish_until = Some(now + 6);
                    s.refresh_confirm_labels();
                    s.toast("Нажмите «Завершить задание» ещё раз в течение 6 секунд для подтверждения");
                    return;
                }
                s.state.confirm_finish_until = None;
                if s.state.board.finish_task(&id, now) {
                    s.state.persist();
                    s.refresh_all();
                    s.refresh_task();
                    s.toast("Задание завершено: собранные ролики отмечены «выдан»");
                } else {
                    s.refresh_confirm_labels();
                }
            });
        }

        // Задание: открыть снова.
        {
            let cc = c.clone();
            ui.on_task_reopen(move |id| {
                let mut s = cc.borrow_mut();
                let id = if id.is_empty() { s.state.task_id.clone() } else { id.to_string() };
                if s.state.board.reopen_task(&id, neurocore::now_ts()) {
                    s.state.persist();
                    s.refresh_all();
                    s.refresh_task();
                    s.toast("Задание снова активно");
                } else {
                    s.toast("Задание уже активно");
                }
            });
        }

        // Задание: убрать ролик.
        {
            let cc = c.clone();
            ui.on_task_item_remove(move |roll_id| {
                let mut s = cc.borrow_mut();
                let tid = s.state.task_id.clone();
                let rid = roll_id.to_string();
                if s.state.board.task(&tid).map(|t| t.status == TaskStatus::Done).unwrap_or(false) {
                    s.toast("Задание завершено - сначала откройте его снова");
                    return;
                }
                if s.state.board.remove_item_from_task(&tid, &rid) {
                    s.state.persist();
                    s.refresh_all();
                    s.refresh_task();
                    s.toast(&format!("Ролик {} убран из задания", rid));
                }
            });
        }

        // Анимация маршрута на карте: зацикленное движение по пути.
        {
            let cc = c.clone();
            ui.on_anim_tick(move || {
                let mut s = cc.borrow_mut();
                let nodes = s.route_nodes();
                let pts: Vec<(f64, f64)> = nodes.iter().map(|(_, x, y)| (*x, *y)).collect();
                if pts.len() < 2 {
                    return;
                }
                let total: f64 = pts
                    .windows(2)
                    .map(|w| ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt())
                    .sum();
                if total <= 0.0 {
                    return;
                }
                // Около 10 секунд на полный круг при логических координатах схемы.
                s.state.anim_t = (s.state.anim_t + 2.0 / total).rem_euclid(1.0);
                let seg = anim_segment(&nodes, &s.state.board.territory, s.state.anim_t);
                // Смена этажа уже перерисовала карту вместе с анимацией.
                if !s.follow_anim_floor(seg.as_ref()) {
                    s.refresh_anim(&nodes, seg.as_ref());
                }
            });
        }
        {
            let cc = c.clone();
            ui.on_anim_toggle(move || {
                let mut s = cc.borrow_mut();
                let on = !s.ui.get_anim_on();
                s.ui.set_anim_on(on);
                if on {
                    let nodes = s.route_nodes();
                    let seg = anim_segment(&nodes, &s.state.board.territory, s.state.anim_t);
                    if !s.follow_anim_floor(seg.as_ref()) {
                        s.refresh_anim(&nodes, seg.as_ref());
                    }
                }
            });
        }

        // Расстояния: «склад → контейнер» и лестница 1 → 2 этаж.
        {
            let cc = c.clone();
            ui.on_dist_edit(move |id, text| {
                let mut s = cc.borrow_mut();
                let id = id.to_string();
                let m = parse_len(&text.to_string());
                if m <= 0.0 {
                    s.toast("Введите расстояние в метрах, например 30");
                    s.refresh_distances();
                    return;
                }
                let ok = s
                    .state
                    .board
                    .territory
                    .set_warehouse_distance_m(&id, m);
                let name = s.state.board.territory.container_name(&id);
                if !ok {
                    let t = &s.state.board.territory;
                    let level = t.container(&id).map(|c| c.level).unwrap_or(1);
                    let min = if level >= 2 {
                        t.stairs_m().unwrap_or(0.0) + 1.0
                    } else {
                        1.0
                    };
                    s.toast(&format!(
                        "До {}: значение {:.1} м не подходит, минимум {:.1} м",
                        name, m, min
                    ));
                    s.refresh_distances();
                    return;
                }
                s.state.persist();
                s.after_territory_change();
                let actual = s
                    .state
                    .board
                    .territory
                    .warehouse_distance_m(&id)
                    .unwrap_or(m);
                s.toast(&format!("До {}: {:.1} м", name, actual));
            });
        }
        {
            let cc = c.clone();
            ui.on_dist_step(move |id, delta| {
                let mut s = cc.borrow_mut();
                let id = id.to_string();
                let cur = s
                    .state
                    .board
                    .territory
                    .warehouse_distance_m(&id)
                    .unwrap_or(0.0);
                let target = (cur + delta as f64).max(1.0);
                let undo = s.state.board.set_warehouse_distance_undoable(&id, target);
                let Some(u) = undo else {
                    s.toast("Дальше уменьшать некуда: минимум пути до контейнера");
                    s.refresh_distances();
                    return;
                };
                s.state.undo.record_edge_distance(u);
                s.state.persist();
                s.after_territory_change();
            });
        }
        {
            let cc = c.clone();
            ui.on_stairs_edit(move |text| {
                let mut s = cc.borrow_mut();
                let m = parse_len(&text.to_string());
                if m <= 0.0 {
                    s.toast("Введите длину лестницы в метрах, например 6");
                    s.refresh_distances();
                    return;
                }
                let undo = s.state.board.set_stairs_undoable(m);
                let Some(u) = undo else {
                    s.toast("Длина лестницы должна быть больше нуля");
                    s.refresh_distances();
                    return;
                };
                s.state.undo.record_edge_distance(u);
                s.state.persist();
                s.after_territory_change();
                let actual = s.state.board.territory.stairs_m().unwrap_or(m);
                s.toast(&format!("Лестница 1 → 2 этаж: {:.1} м", actual));
            });
        }

        // Сброс схемы к стандартной (ролики и задания не трогаем).
        {
            let cc = c.clone();
            ui.on_territory_reset(move || {
                let mut s = cc.borrow_mut();
                let now = neurocore::now_ts();
                if !confirm_armed(s.state.confirm_schema_until, now) {
                    s.state.confirm_schema_until = Some(now + 6);
                    s.toast(
                        "Сброс схемы заменит позиции, расстояния и проходы. Нажмите ещё раз в течение 6 секунд",
                    );
                    return;
                }
                s.state.confirm_schema_until = None;
                s.state.board.territory = neurocore::territory::seed_territory();
                s.state.persist();
                s.restart_anim();
                s.rebuild_route();
                s.refresh_all();
                s.refresh_map();
                s.toast("Схема сброшена к стандартной: контейнеры 1–4 в ряд, 5–8 над ними");
            });
        }

        // Сканер: ручная фиксация значений.
        {
            let cc = c.clone();
            ui.on_scan_freeze(move || {
                let s = cc.borrow();
                s.scanner.freeze();
            });
        }
        {
            let cc = c.clone();
            ui.on_barcode_found(move |code| {
                cc.borrow_mut().show_barcode(code.to_string());
            });
        }
        {
            let cc = c.clone();
            ui.on_scan_code_open(move || {
                cc.borrow_mut().open_barcode_cell();
            });
        }

        // Задание: маршрут.
        {
            let cc = c.clone();
            ui.on_task_route(move || {
                let mut s = cc.borrow_mut();
                let tid = s.state.task_id.clone();
                match s.state.board.route_for_task(&tid) {
                    Some(r) => {
                        s.state.route = Some(r);
                        s.state.route_src = RouteSrc::Task(tid.clone());
                        s.restart_anim();
                        s.state.route_back_screen = 4;
                        s.ui.set_route_title(format!("Маршрут по заданию {}", tid).into());
                        s.refresh_all();
                        s.ui.set_screen(5);
                    }
                    None => s.toast("Задание не найдено"),
                }
            });
        }

        // Маршрут по отмеченным роликам.
        {
            let cc = c.clone();
            ui.on_route_build_selected(move || {
                let mut s = cc.borrow_mut();
                let ids: Vec<String> = s.state.selected.iter().cloned().collect();
                let r = s.state.board.route_for_rolls(&ids);
                s.ui.set_route_title(
                    if ids.is_empty() {
                        "Маршрут (ролики не отмечены)".to_string()
                    } else {
                        format!("Маршрут по отмеченным роликам ({})", ids.len())
                    }
                    .into(),
                );
                s.state.route = Some(r);
                s.state.route_src = RouteSrc::Rolls(ids.clone());
                s.restart_anim();
                s.state.route_back_screen = 0;
                s.refresh_all();
                s.ui.set_screen(5);
            });
        }

        // Маршрут: продолжить сохранённый маршрут с главной.
        {
            let cc = c.clone();
            ui.on_route_open(move || {
                let mut s = cc.borrow_mut();
                if s.state.route.is_some() {
                    s.state.route_back_screen = 0;
                    s.refresh_route();
                    s.ui.set_screen(5);
                } else {
                    s.toast("Маршрут ещё не построен: откройте задание или отметьте ролики");
                }
            });
        }

        // Маршрут: назад.
        {
            let cc = c.clone();
            ui.on_route_back(move || {
                let s = cc.borrow_mut();
                let back = s.state.route_back_screen;
                s.ui.set_screen(back);
                if back == 0 {
                    s.refresh_all();
                } else if back == 4 {
                    s.refresh_task();
                }
            });
        }

        // Редактор расстояний: назад к экрану, откуда открыт.
        {
            let cc = c.clone();
            ui.on_edges_back(move || {
                let mut s = cc.borrow_mut();
                let back = s.state.edges_back_screen;
                s.ui.set_screen(back);
                s.after_territory_change();
                s.refresh_all();
            });
        }

        // Рёбра: изменить расстояние.
        {
            let cc = c.clone();
            ui.on_edge_step(move |id, delta| {
                let mut s = cc.borrow_mut();
                let id = id.to_string();
                if let Some(e) = s.state.board.territory.edges.iter_mut().find(|e| e.id == id) {
                    e.distance_m = (e.distance_m + delta as f64).clamp(1.0, 2000.0);
                }
                s.state.persist();
                s.after_territory_change();
            });
        }

        // Рёбра: закрыть/открыть.
        {
            let cc = c.clone();
            ui.on_edge_toggle_closed(move |id| {
                let mut s = cc.borrow_mut();
                let id = id.to_string();
                if let Some(e) = s.state.board.territory.edges.iter_mut().find(|e| e.id == id) {
                    e.closed = !e.closed;
                }
                s.state.persist();
                s.after_territory_change();
            });
        }

        // Сброс подписей подтверждения после истечения 6 секунд.
        {
            let cc = c.clone();
            ui.on_confirm_tick(move || {
                let mut s = cc.borrow_mut();
                let now = neurocore::now_ts();
                let any_expired = confirm_expired(s.state.confirm_delete_until, now)
                    || confirm_expired(s.state.confirm_finish_until, now)
                    || confirm_expired(s.state.confirm_reset_until, now)
                    || confirm_expired(s.state.confirm_schema_until, now);
                if any_expired {
                    s.state.confirm_delete_until = None;
                    s.state.confirm_finish_until = None;
                    s.state.confirm_reset_until = None;
                    s.state.confirm_schema_until = None;
                    s.refresh_confirm_labels();
                }
                if let Some(result) = google_ocr::take_login_result() {
                    s.apply_login_result(result);
                }
            });
        }

        // Настройки: сохранить (эксперт).
        {
            let cc = c.clone();
            ui.on_settings_save(move || {
                let mut s = cc.borrow_mut();
                let parse = |t: String, def: f64, lo: f64, hi: f64| -> f64 {
                    t.trim()
                        .replace(',', ".")
                        .parse::<f64>()
                        .ok()
                        .filter(|v| v.is_finite())
                        .map(|v| v.clamp(lo, hi))
                        .unwrap_or(def)
                };
                let def = Settings::default();
                let speed = parse(s.ui.get_settings_speed().to_string(), def.walk_speed_m_per_min, 5.0, 300.0);
                let cp = parse(s.ui.get_settings_climb_penalty().to_string(), def.climb_penalty_m, 0.0, 1000.0);
                let dp = parse(s.ui.get_settings_descent_penalty().to_string(), def.descent_penalty_m, 0.0, 1000.0);
                let cs = parse(s.ui.get_settings_climb_seconds().to_string(), def.climb_seconds, 0.0, 3600.0);
                let ds = parse(s.ui.get_settings_descent_seconds().to_string(), def.descent_seconds, 0.0, 3600.0);
                let st = &mut s.state.board.territory.settings;
                st.walk_speed_m_per_min = speed;
                st.climb_penalty_m = cp;
                st.descent_penalty_m = dp;
                st.climb_seconds = cs;
                st.descent_seconds = ds;
                s.state.persist();
                s.after_territory_change();
                s.refresh_all();
                s.toast("Настройки сохранены, время маршрута пересчитано");
            });
        }

        // Плитки капсулы перерисовываются при смене геометрии и активной вкладки;
        // стекло по живому кадру — только там, где есть Skia (S2).
        {
            let cc = c.clone();
            let last_refresh = std::cell::Cell::new(
                std::time::Instant::now() - std::time::Duration::from_secs(1),
            );
            ui.on_dock_refresh(move || {
                // Прокрутка шлёт viewport-y каждый кадр: пересборка штампов и снимок
                // стекла чаще 8 раз в секунду не нужны и давали рывки.
                let now = std::time::Instant::now();
                if now.duration_since(last_refresh.get())
                    < std::time::Duration::from_millis(DOCK_REFRESH_MS)
                {
                    return;
                }
                last_refresh.set(now);
                let s = cc.borrow();
                refresh_dock_tiles(&s.ui);
                #[cfg(target_os = "android")]
                schedule_dock_glass(&s.ui.as_weak());
            });
        }

        // Подписи под иконками капсулы и плавность анимаций в модели склада.
        {
            let cc = c.clone();
            ui.on_anim_set(move |level| {
                let mut s = cc.borrow_mut();
                let level = (level as f64).clamp(0.1, 2.0);
                s.state.board.territory.settings.anim = level;
                let _ = s.state.persist();
                s.ui.set_anim(level as f32);
            });
            let cc = c.clone();
            ui.on_nav_labels_set(move |on| {
                let mut s = cc.borrow_mut();
                s.state.board.territory.settings.nav_labels = on;
                s.state.persist();
                s.ui.set_nav_labels(on);
                refresh_dock_tiles(&s.ui);
                #[cfg(target_os = "android")]
                schedule_dock_glass(&s.ui.as_weak());
            });
        }

        // Облако: включение, поставщик, ключи, вход в Google (PLAN §4.1).
        {
            let cc = c.clone();
            ui.on_cloud_toggle(move || {
                let s = cc.borrow();
                let mut cfg = cloud_ocr::config();
                cfg.enabled = !cfg.enabled;
                cloud_ocr::set_config(cfg.clone());
                s.refresh_all();
                s.toast(if cfg.enabled {
                    "Облако включено: неполный разбор перечитывается облаком"
                } else {
                    "Облако выключено: только локальное распознавание"
                });
            });
        }
        {
            let cc = c.clone();
            ui.on_cloud_provider_toggle(move || {
                let s = cc.borrow();
                let mut cfg = cloud_ocr::config();
                cfg.provider = match cfg.provider {
                    cloud_ocr::CloudProvider::Google => cloud_ocr::CloudProvider::OcrSpace,
                    cloud_ocr::CloudProvider::OcrSpace => cloud_ocr::CloudProvider::Google,
                };
                cloud_ocr::set_config(cfg.clone());
                s.refresh_all();
                s.toast(&format!("Поставщик облака: {}", cfg.provider.title()));
            });
        }
        {
            let cc = c.clone();
            ui.on_cloud_save_key(move || {
                let s = cc.borrow();
                let mut cfg = cloud_ocr::config();
                cfg.api_key = s.ui.get_cloud_key().trim().to_string();
                cloud_ocr::set_config(cfg);
                s.refresh_all();
                s.toast("Ключ OCR.space сохранён");
            });
        }
        {
            let cc = c.clone();
            ui.on_cloud_google_login(move || {
                let s = cc.borrow();
                let cfg = cloud_ocr::config();
                if cfg.google.is_authorized() {
                    s.toast("Google: вход уже выполнен");
                    return;
                }
                if !cfg.google.can_login() {
                    s.toast("Вход в Google не настроен в этой сборке: нужны ключи OAuth при сборке APK");
                    return;
                }
                s.ui.set_google_error("".into());
                google_ocr::start_login(cfg.google.clone());
                s.ui.set_cloud_google_label("Вход в Google…".into());
                s.toast("Вход в Google: беру аккаунт телефона, браузер — только если его нет");
            });
        }
        {
            let cc = c.clone();
            ui.on_login_poll(move || {
                let cfg = cloud_ocr::config();
                if let Some(result) = google_ocr::poll_login(&cfg.google) {
                    cc.borrow_mut().apply_login_result(result);
                }
            });
        }
        {
            let cc = c.clone();
            ui.on_cloud_google_logout(move || {
                let s = cc.borrow();
                let mut cfg = cloud_ocr::config();
                cloud_ocr::sign_out_google(&mut cfg);
                cloud_ocr::set_config(cfg);
                s.ui.set_google_error("".into());
                s.refresh_all();
                s.toast("Google: выход выполнен, облако работает через OCR.space");
            });
        }
        {
            let cc = c.clone();
            ui.on_cloud_ask_yes(move || {
                let s = cc.borrow();
                let mut cfg = cloud_ocr::config();
                cfg.google_asked = true;
                cfg.provider = cloud_ocr::CloudProvider::Google;
                cloud_ocr::set_config(cfg.clone());
                s.ui.set_screen(0);
                s.refresh_all();
                if cfg.google.can_login() {
                    s.ui.set_google_error("".into());
                    google_ocr::start_login(cfg.google.clone());
                    s.ui.set_cloud_google_label("Вход в Google…".into());
                    s.toast("Вход в Google: беру аккаунт телефона, браузер — только если его нет");
                } else {
                    s.toast("Вход в Google не настроен в этой сборке: нужны ключи OAuth при сборке APK");
                }
            });
        }
        {
            let cc = c.clone();
            ui.on_cloud_ask_no(move || {
                let s = cc.borrow();
                let mut cfg = cloud_ocr::config();
                cloud_ocr::decline_google(&mut cfg);
                cloud_ocr::set_config(cfg);
                s.ui.set_google_error("".into());
                s.ui.set_screen(0);
                s.refresh_all();
                s.toast("Работаем без Google: облако через OCR.space");
            });
        }

        // Автообучение: переключатель и лимит данных (PLAN A15–A17).
        {
            let cc = c.clone();
            ui.on_autotrain_toggle(move || {
                let mut s = cc.borrow_mut();
                let on = !s.state.board.territory.settings.autotrain;
                s.state.board.territory.settings.autotrain = on;
                dataset::set_autotrain(on);
                s.state.persist();
                s.refresh_all();
                s.refresh_autotrain_note();
                s.toast(if on { "Автообучение включено" } else { "Автообучение выключено" });
            });
        }
        {
            let cc = c.clone();
            ui.on_autotrain_save(move || {
                let mut s = cc.borrow_mut();
                let mb = s
                    .ui
                    .get_autotrain_limit()
                    .trim()
                    .replace(',', ".")
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .map(|v| v.clamp(1.0, 4096.0))
                    .unwrap_or(150.0);
                s.state.board.territory.settings.autotrain_limit_mb = mb;
                dataset::set_limit_bytes((mb * 1024.0 * 1024.0) as u64);
                s.state.persist();
                let (n, bytes) = dataset::stats();
                s.refresh_all();
                s.toast(&format!(
                    "Лимит {:.0} МБ: {n} примеров, занято {:.1} МБ",
                    mb,
                    bytes as f64 / (1024.0 * 1024.0)
                ));
            });
        }

        // Экспорт JSON (эксперт).
        {
            let cc = c.clone();
            ui.on_export_json(move || {
                let s = cc.borrow_mut();
                let json = s.state.board.export_json();
                s.ui.set_export_text(json.into());
                s.toast("JSON выгружен в поле ниже - можно скопировать");
            });
        }

        // Импорт JSON (эксперт).
        {
            let cc = c.clone();
            ui.on_import_json(move || {
                let mut s = cc.borrow_mut();
                let text = s.ui.get_export_text().to_string();
                match Board::import_json(&text) {
                    Ok(b) => {
                        s.state.board = b;
                        s.state.selected.clear();
                        s.state.detail_id.clear();
                        s.state.task_id.clear();
                        s.state.route = None;
                        s.state.route_src = RouteSrc::None;
                        s.restart_anim();
                        s.state.undos.clear();
                        s.state.reset_undo();
                        s.state.persist();
                        s.refresh_all();
                        s.toast("Данные импортированы");
                    }
                    Err(e) => s.toast(&format!("Импорт не удался: {}", e)),
                }
            });
        }

        // Сброс демо (эксперт).
        {
            let cc = c.clone();
            ui.on_reset_demo(move || {
                let mut s = cc.borrow_mut();
                let now = neurocore::now_ts();
                if !confirm_armed(s.state.confirm_reset_until, now) {
                    s.state.confirm_reset_until = Some(now + 6);
                    s.refresh_confirm_labels();
                    s.toast("Нажмите «Сбросить схему и демо-данные» ещё раз в течение 6 секунд для подтверждения");
                    return;
                }
                s.state.confirm_reset_until = None;
                let t = neurocore::seed_territory();
                let rolls = neurocore::demo_rolls(now);
                s.state.board = Board {
                    rolls,
                    tasks: Vec::new(),
                    history: Vec::new(),
                    territory: t,
                    next_roll: 19,
                    next_task: 1,
                    next_history: 1,
                };
                s.state.board.next_roll = s.state.board.rolls.len() as u32 + 1;
                s.state.selected.clear();
                s.state.detail_id.clear();
                s.state.task_id.clear();
                s.state.route = None;
                s.state.route_src = RouteSrc::None;
                s.state.search.clear();
                s.state.undos.clear();
                s.state.reset_undo();
                s.ui.set_search_text("".into());
                s.state.persist();
                s.refresh_all();
                s.toast("Демо-данные и примерная схема восстановлены");
            });
        }
    }

    fn ui_of(c: &Rc<RefCell<Controller>>) -> Rc<MainWindow> {
        c.borrow().ui.clone()
    }
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "C" fn android_main(app: slint::android::AndroidApp) {
    let db_path = app
        .internal_data_path()
        .map(|p| p.join("neurogruzchik.sqlite"))
        .unwrap_or_else(|| PathBuf::from("neurogruzchik.sqlite"));
    if let Some(parent) = db_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let app_for_camera = app.clone();
    // Передний план нужен входу в Google: в фоне Android режет сеть, и обмен
    // кода падал с «нет связи». Код ждёт возврата пользователя в приложение.
    slint::android::init_with_event_listener(app, |event| {
        use slint::android::android_activity::{MainEvent, PollEvent};
        match event {
            PollEvent::Main(MainEvent::Resume { .. }) => google_ocr::set_foreground(true),
            PollEvent::Main(MainEvent::Pause) => google_ocr::set_foreground(false),
            _ => {}
        }
    })
    .unwrap();
    crate::android_glue::set_app(app_for_camera);
    run_app(db_path);
}

/// Запуск UI. На не-Android сборке позволяет запускать настольную версию.
pub fn run_app(db_path: PathBuf) {
    let ui = MainWindow::new().expect("MainWindow");
    // Обои вместо синего градиента: тон стекла капсулы считается от фона под ней.
    let (ww, wh, wrgba) = glass::wallpaper();
    let wp = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&wrgba, ww, wh);
    ui.set_wallpaper(slint::Image::from_rgba8(wp));
    #[cfg(target_os = "android")]
    {
        install_glass(&ui);
        // Первый снимок — когда окно уже что-то нарисовало.
        let weak = ui.as_weak();
        let first = slint::Timer::default();
        first.start(
            slint::TimerMode::SingleShot,
            std::time::Duration::from_millis(350),
            move || refresh_dock_glass(&weak),
        );
        std::mem::forget(first);
    }
    let controller = Controller::new(ui, db_path);
    let handle = controller.borrow().ui.clone();
    handle.run().expect("slint event loop");
    drop(controller);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh_state() -> AppState {
        AppState::new(PathBuf::from(":memory:"))
    }

    /// Кнопка «Отменить» появляется только когда есть шаг, и подпись — из стека.
    #[test]
    fn undo_button_follows_stack() {
        let mut st = fresh_state();
        assert_eq!(st.undo_button(), (false, "Отменить".to_string()));
        let r = st.board.roll("Р-001").unwrap().clone();
        st.board.move_roll("Р-001", r.location.clone(), "", 1_700_000_000).ok();
        st.record_move("Р-001", r.location.clone(), r.status);
        let (visible, label) = st.undo_button();
        assert!(visible);
        assert_eq!(label, "Отменить: перемещение Р-001");
        st.reset_undo();
        assert!(!st.undo_button().0);
    }

    /// Отмена шага «Забрал» через стек возвращает статус и снимает запись кнопки «Забрал».
    #[test]
    fn app_undo_step_restores_take_and_drops_take_button_entry() {
        let mut st = fresh_state();
        let now = 1_700_000_000;
        let u = st.board.take_roll("Р-002", now).unwrap();
        st.record_take(u.clone());
        st.undos.insert("Р-002".to_string(), u);
        assert_eq!(st.board.roll("Р-002").unwrap().status, RollStatus::Issued);

        assert_eq!(st.undo_step(now + 1).as_deref(), Some("забрал Р-002"));
        assert_eq!(st.board.roll("Р-002").unwrap().status, RollStatus::AtPlace);
        assert!(st.undos.is_empty(), "запись кнопки «Забрал» должна сняться");
        assert!(st.undo_step(now + 1).is_none());
    }

    /// Перемещение отменяется через AppState тем же путём, что и кнопкой в UI.
    #[test]
    fn app_undo_step_restores_previous_location() {
        let mut st = fresh_state();
        let now = 1_700_000_000;
        let before = st.board.roll("Р-003").unwrap().location.clone();
        let to = neurocore::Location {
            container: "К09".to_string(),
            storage: StorageKind::Pile,
            section: 0,
            level: 0,
            note: "проход".to_string(),
        };
        st.board.move_roll("Р-003", to, "", now).unwrap();
        st.record_move("Р-003", before.clone(), RollStatus::AtPlace);
        assert_eq!(st.undo_step(now + 1).as_deref(), Some("перемещение Р-003"));
        assert_eq!(st.board.roll("Р-003").unwrap().location, before);
        assert_eq!(st.board.roll("Р-003").unwrap().status, RollStatus::AtPlace);
    }

    /// Правка отсеков и полок попадает в стек и отменяется кнопкой «Отменить».
    #[test]
    fn app_undo_step_restores_container_params() {
        let mut st = fresh_state();
        let now = 1_700_000_000;
        let before = {
            let c = st.board.territory.container("К01").unwrap();
            (c.sections, c.shelves)
        };
        let ids = vec!["К01".to_string()];
        let (n, undo) = st
            .board
            .set_container_params_undoable(&ids, Some(4), Some(5))
            .unwrap();
        assert_eq!(n, 1);
        st.undo.record_container_params(undo.expect("правка изменила параметры"));
        let c = st.board.territory.container("К01").unwrap();
        assert_eq!((c.sections, c.shelves), (4, 5));

        assert_eq!(st.undo_step(now).as_deref(), Some("отсеки К01"));
        let c = st.board.territory.container("К01").unwrap();
        assert_eq!((c.sections, c.shelves), before, "отмена вернула отсеки и полки");
        assert!(!st.undo_button().0, "стек пуст — кнопка скрыта");
    }

    /// Правка расстояния «склад → контейнер» отменяется и возвращает путь.
    #[test]
    fn app_undo_step_restores_warehouse_distance() {
        let mut st = fresh_state();
        let now = 1_700_000_000;
        let before = st.board.territory.warehouse_distance_m("К05").unwrap();
        let undo = st
            .board
            .set_warehouse_distance_undoable("К05", before + 15.0)
            .expect("расстояние изменилось");
        st.undo.record_edge_distance(undo);
        let moved = st.board.territory.warehouse_distance_m("К05").unwrap();
        assert!((moved - (before + 15.0)).abs() < 0.2, "стало {moved}");

        let label = st.undo_step(now).expect("шаг применим");
        assert!(label.starts_with("расстояние "), "подпись: {label}");
        let back = st.board.territory.warehouse_distance_m("К05").unwrap();
        assert!((back - before).abs() < 0.2, "вернулось {back}, ждали {before}");
    }

    /// Отмена отметки «собран» снимает её и не откатывает статус ролика.
    #[test]
    fn app_undo_step_removes_collected_mark_only() {
        let mut st = fresh_state();
        let now = 1_700_000_000;
        let task = st.board.create_task("Сборка", &["Р-002".to_string()], now);
        assert!(st.board.mark_collected(&task, "Р-002", true, now));
        let status = st.board.roll("Р-002").unwrap().status;
        st.record_collected(&task, "Р-002");

        assert_eq!(st.undo_step(now + 1).as_deref(), Some("собран Р-002"));
        assert!(!st.board.task(&task).unwrap().items[0].collected);
        assert_eq!(st.board.roll("Р-002").unwrap().status, status);
        assert!(!st.undo_button().0);
    }

    /// Кнопка в верхней строке связана с колбэком `undo()`.
    #[test]
    fn ui_has_undo_button() {
        let ui = include_str!("../ui/app.slint");
        assert!(ui.contains("callback undo();"), "колбэк undo объявлен");
        assert!(ui.contains("root.undo();"), "кнопка зовёт колбэк");
        assert!(ui.contains("undo_visible"), "видимость кнопки ведёт Rust");
        assert!(ui.contains("Отменить"), "подпись кнопки на месте");
    }

    /// Результат входа забирает таймер, работающий на любом экране.
    #[test]
    fn ui_polls_login_result_on_every_screen() {
        let ui = include_str!("../ui/app.slint");
        assert!(ui.contains("callback login_poll();"), "колбэк опроса объявлен");
        let idx = ui.find("root.login_poll();").expect("таймер опроса входа");
        let block = &ui[idx.saturating_sub(300)..idx];
        assert!(
            block.contains("running: true"),
            "опрос входа не должен зависеть от экрана: иначе вход теряется"
        );
    }

    /// Окно про Google говорит правду: спрашиваем при каждом запуске, пока
    /// выбран Google и входа нет, а «Нет» переключает на OCR.space.
    #[test]
    fn ui_google_question_explains_repeat_and_decline() {
        let ui = include_str!("../ui/app.slint");
        assert!(ui.contains("при каждом запуске"), "нет объяснения повтора");
        assert!(ui.contains("переключит облако на OCR.space"), "нет последствия отказа");
        assert!(ui.contains("root.cloud_ask_yes();"), "кнопка входа связана");
        assert!(ui.contains("root.cloud_ask_no();"), "кнопка отказа связана");
    }

    /// Кнопка «Распознать облаком» стоит под превью камеры: человек видит кадр
    /// и может отправить его в облако, не прокручивая поля (иначе превью уезжает
    /// вверх и непонятно, что именно распознаётся).
    #[test]
    fn ui_cloud_button_sits_under_camera_preview() {
        let ui = include_str!("../ui/app.slint");
        let start = ui.find("if (root.screen == 12)").expect("экран сканера");
        let screen = &ui[start..];
        let preview = screen.find("source: root.scan_preview").expect("превью камеры");
        let button = screen.find("label: \"Распознать облаком\"").expect("кнопка облака");
        let first_field = screen.find("label: \"Название ткани\"").expect("первое поле");
        assert!(preview < button, "кнопка должна быть ниже превью");
        assert!(button < first_field, "кнопка должна быть выше полей, чтобы превью не уезжало");
        // Превью и кнопка вне прокрутки: иначе при прокрутке полей кадр уезжает
        // вверх, и человек жмёт «Распознать облаком» вслепую.
        assert!(
            ui.contains("if (root.screen != 12 && root.screen != 14) : ScrollView {"),
            "экран сканера снова внутри общей прокрутки"
        );
        let fields_scroll = screen.find("ScrollView {").expect("прокрутка полей");
        assert!(preview < fields_scroll, "превью внутри прокрутки полей");
        assert!(button < fields_scroll, "кнопка облака внутри прокрутки полей");
    }

    /// Смена экрана проявляется плавно: у каждого блока экрана своя opacity-анимация,
    /// а `page_anim` сбрасывается по `changed screen`. Без этого новый экран
    /// появляется рывком, и переход читается как «залипание».
    #[test]
    fn каждый_экран_проявляется_плавно() {
        let ui = include_str!("../ui/app.slint");
        let screens = ui.matches("if (root.screen ==").count();
        let fades = ui
            .matches("animate opacity { duration: root.page_ms; easing: ease-out; }")
            .count();
        assert!(screens >= 17, "экранов стало меньше: {screens}");
        assert_eq!(fades, screens, "не у каждого экрана есть проявление");
        assert!(
            ui.contains("property <duration> page_ms: 500ms * root.anim;"),
            "длительность перехода не связана с ползунком плавности"
        );
        assert!(ui.contains("property <float> page_anim: 1.0;"), "нет page_anim");
        assert!(
            ui.contains("changed screen => { root.page_anim = 0.0; }"),
            "page_anim не сбрасывается при смене экрана"
        );
    }

    /// Ползунок плавности (R8.2): все длительности считаются от root.anim,
    /// в «Ещё» стоит ползунок, а не выключатель, и 0 % даёт ноль.
    #[test]
    fn ползунок_плавности_связан_с_длительностями() {
        let ui = include_str!("../ui/app.slint");
        for (name, base) in [
            ("page_ms", "500ms"),
            ("dock_ms", "500ms"),
            ("press_ms", "120ms"),
            ("tile_fade_ms", "200ms"),
        ] {
            assert!(
                ui.contains(&format!("property <duration> {name}: {base} * root.anim;")),
                "длительность {name} не считается от ползунка"
            );
        }
        assert!(ui.contains("callback anim_set(float);"), "нет callback ползунка");
        assert!(ui.contains("in-out property <float> anim: 1.0;"), "нет настройки плавности");
        assert!(ui.contains("component AnimSlider inherits Rectangle {"), "нет ползунка");
        assert!(ui.contains("root.anim_set(v);"), "ползунок не связан с настройкой");
        assert!(
            ui.contains("Плавность анимаций: \\{root.anim_pct} %"),
            "нет подписи с процентами"
        );
        assert!(!ui.contains("callback smooth_set(bool);"), "старый выключатель остался");
        assert!(ui.contains("(root.value - 0.1) / 1.9"), "ползунок не 10…200 %");
    }

    /// Гейт спеки: числа из R8.2 и код обязаны совпадать. Правишь одно — краснеет тест,
    /// поэтому спека и ползунок не расходятся молча (§23.13).
    #[test]
    fn спека_ползунка_совпадает_с_кодом() {
        let spec = include_str!("../../docs/UI27_REQUIREMENTS.md");
        let ui = include_str!("../ui/app.slint");
        for needle in [
            "### R8.2. Слайдер плавности в настройках",
            "пороги где уже перебор можно отметить ненавязчиво",
            "10…200 %",
            "По умолчанию 100 %",
            "засечки на треке — 35 %",
            "почти мгновенно",
            "излишне медленно",
        ] {
            assert!(spec.contains(needle), "в R8.2 нет «{needle}»");
        }
        for needle in [
            "property <duration> page_ms: 500ms * root.anim;",
            "property <duration> press_ms: 120ms * root.anim;",
            "property <duration> tile_fade_ms: 200ms * root.anim;",
            "(root.value - 0.1) / 1.9",
            "tick_fast := Rectangle {",
            "tick_slow := Rectangle {",
        ] {
            assert!(ui.contains(needle), "в коде нет «{needle}» из R8.2");
        }
    }

    /// Смена вкладки в капсуле — кросс-фейд: активная плитка лежит поверх обычной
    /// и проявляется по прозрачности, а не подменяет картинку.
    #[test]
    fn вкладка_капсулы_меняется_кросс_фейдом() {
        let ui = include_str!("../ui/app.slint");
        for i in 0..4 {
            assert!(
                ui.contains(&format!("in-out property <image> dock_tile{i}_on;")),
                "нет активного растра плитки {i}"
            );
        }
        assert!(
            ui.contains("opacity: root.active ? 1.0 : 0.0;")
                && ui.contains("animate opacity { duration: root.fade_ms; easing: ease-out; }"),
            "активная плитка не проявляется кросс-фейдом"
        );
    }

    /// Капсула появляется и уходит плавно: создаётся всегда, а видимость, сдвиг и
    /// прозрачность ведёт анимируемая копия `dock_fade_anim` (требование владельца
    /// 02.01.2027 — обратная анимация, не только появление).
    #[test]
    fn капсула_появляется_и_уходит_плавно() {
        let ui = include_str!("../ui/app.slint");
        assert!(
            ui.contains("property <float> dock_fade: root.show_nav && !root.glass_probe ? 1.0 : 0.0;"),
            "нет плавного появления капсулы"
        );
        assert!(
            ui.contains("property <float> dock_fade_anim: root.dock_fade;")
                && ui.contains("animate dock_fade_anim { duration: root.dock_ms; easing: ease-out; }"),
            "нет анимируемой копии видимости: уход капсулы будет мгновенным"
        );
        assert!(
            ui.contains("opacity: root.glass_probe ? 0 : root.dock_fade_anim;")
                && ui.contains("visible: !root.glass_probe && root.dock_fade_anim > 0.002;")
                && ui.contains("y: root.dock_top + (1 - root.dock_fade_anim) * 14px;"),
            "прозрачность, видимость и сдвиг должны идти от анимируемой копии"
        );
        // На время снимка капсула обязана исчезать мгновенно: иначе она попадает
        // в кадр запасной заливкой и стекло строится по затемнённому фону.
        assert!(
            ui.contains("visible: !root.glass_probe && root.dock_fade_anim > 0.002;"),
            "снимок для стекла снова захватывает саму капсулу"
        );
        assert!(
            !ui.contains("opacity: root.dock_fade;"),
            "капсула снова гасится мгновенно по неанимируемому свойству"
        );
        assert!(
            !ui.contains("if (root.show_nav && !root.glass_probe) : GlassDock {"),
            "капсула всё ещё создаётся по условию: исчезновение будет мгновенным"
        );
    }

    /// Прокрутка обновляет стекло капсулы, но не чаще 8 раз в секунду: без ограничения
    /// пересборка штампов на каждом кадре давала рывки (жалоба владельца 02.01.2027).
    #[test]
    fn прокрутка_обновляет_капсулу_с_ограничением_частоты() {
        let ui = include_str!("../ui/app.slint");
        assert!(
            ui.contains("changed viewport-y => { root.dock_refresh(); }"),
            "стекло капсулы не видит прокрутку"
        );
        assert!(ui.contains("ScrollView {"), "прокрутка пропала");
        assert!(
            include_str!("lib.rs").contains("const DOCK_REFRESH_MS: u64 = 120;"),
            "нет ограничения частоты пересборки дока"
        );
    }

    /// Кнопки откликаются на нажатие: без анимации нажатие видно только по факту
    /// действия, и экран кажется «залипшим».
    #[test]
    fn кнопки_гаснут_при_нажатии() {
        let ui = include_str!("../ui/app.slint");
        assert_eq!(
            ui.matches("pressed when ta.pressed : { opacity: 0.78; }").count(),
            2,
            "отклик на нажатие потерян у одной из кнопок"
        );
        assert_eq!(
            ui.matches("animate opacity { duration: 90ms; easing: ease-out; }").count(),
            2,
            "у кнопок нет анимации нажатия"
        );
    }

    /// Облако читает кадры само: отправка живёт в потоке камеры, а не в
    /// обработчике кнопки, иначе интерфейс ждал бы ответ 2–5 секунд.
    #[test]
    fn ui_scan_screen_explains_background_cloud() {
        let ui = include_str!("../ui/app.slint");
        assert!(
            ui.contains("Облако читает кадры само"),
            "экран сканера не объясняет авто-облако"
        );
    }

    /// Один номер экрана — один блок контента. Дубль 14 (вопрос про Google и
    /// редактор схемы) запирал приложение в редакторе при первом запуске.
    #[test]
    fn ui_screen_numbers_are_unique() {
        let ui = include_str!("../ui/app.slint");
        let mut seen: Vec<i32> = Vec::new();
        for line in ui.lines() {
            let t = line.trim();
            let Some(rest) = t.strip_prefix("if (root.screen == ") else {
                continue;
            };
            let Some((num, tail)) = rest.split_once(')') else {
                continue;
            };
            if !tail.trim_start().starts_with(':') {
                continue;
            }
            let n: i32 = num.trim().parse().expect("номер экрана");
            assert!(!seen.contains(&n), "экран {n} описан в app.slint дважды");
            seen.push(n);
        }
        assert!(seen.contains(&SCREEN_MAP_EDIT), "редактор схемы есть");
        assert!(seen.contains(&SCREEN_ASK_GOOGLE), "вопрос про Google есть");
        assert_ne!(SCREEN_ASK_GOOGLE, SCREEN_MAP_EDIT, "разные экраны");
    }

    #[test]
    fn confirm_armed_only_within_deadline() {
        assert!(!confirm_armed(None, 100));
        assert!(confirm_armed(Some(106), 100));
        assert!(confirm_armed(Some(100), 100));
        assert!(!confirm_armed(Some(99), 100));
        assert!(!confirm_expired(None, 100));
        assert!(!confirm_expired(Some(100), 100));
        assert!(confirm_expired(Some(99), 100));
    }

    #[test]
    fn map_view_roundtrip_matches_container_position() {
        let t = neurocore::seed_territory();
        let mv = map_view(&t);
        for c in &t.containers {
            let mx = mv.fx(c.x) as f64;
            let my = mv.fy(c.y) as f64;
            assert!((mv.world_x(mx) - c.x).abs() < 0.2, "x roundtrip {}", c.id);
            assert!((mv.world_y(my) - c.y).abs() < 0.2, "y roundtrip {}", c.id);
        }
        let c = t.container("К01").unwrap();
        let mx = mv.fx(c.x) as f64;
        let my = mv.fy(c.y) as f64;
        assert!(mv.world_x(mx + 0.1) > c.x + 10.0);
        assert!(mv.world_y(my + 0.1) > c.y + 10.0);
    }

    /// Трекинг Inter по кеглям и весам: посчитан `tools/font_metrics` по метрикам
    /// SF Pro с учётом HIG (docs/IOS27_STYLE.md §12.4).
    const INTER_TRACKING: &[(f32, u32, f32)] = &[
        (10.0, 400, 0.09),
        (10.0, 700, 0.20),
        (11.0, 400, 0.10),
        (11.0, 700, 0.22),
        (12.0, 400, 0.04),
        (12.0, 700, 0.17),
        (13.0, 400, -0.04),
        (13.0, 700, 0.11),
        (14.0, 400, -0.11),
        (14.0, 700, 0.05),
        (15.0, 400, -0.18),
        (15.0, 700, -0.01),
        (16.0, 400, -0.26),
        (16.0, 700, -0.08),
        (17.0, 400, -0.37),
        (17.0, 700, -0.18),
        (18.0, 400, -0.38),
        (18.0, 700, -0.18),
        (20.0, 400, -1.59),
        (20.0, 700, -1.29),
    ];

    /// Без импорта Inter на телефоне нет: Android не отдаёт его системе, и текст
    /// рисуется Roboto — чужой метрикой и чужим трекингом.
    #[test]
    fn ui_embeds_inter() {
        let ui = include_str!("../ui/app.slint");
        for f in [
            "Inter-Light.ttf",
            "Inter-Regular.ttf",
            "Inter-Medium.ttf",
            "Inter-SemiBold.ttf",
        ] {
            assert!(ui.contains(&format!("import \"fonts/{f}\";")), "нет импорта {f}");
        }
    }

    /// Сглаживание как на iOS — это не только форма глифа: у каждого кегля свой
    /// трекинг. Проверяем, что все надписи и поля ввода его получили.
    #[test]
    fn every_text_uses_inter_with_tracking() {
        let ui = include_str!("../ui/app.slint");
        let lines: Vec<&str> = ui.lines().collect();
        let mut checked = 0;
        let mut i = 0;
        while i < lines.len() {
            let start = lines[i];
            let trimmed = start.trim_start();
            let is_widget = trimmed.starts_with("Text {")
                || trimmed.starts_with("LineEdit {")
                || trimmed.ends_with(": Text {")
                || trimmed.ends_with(": LineEdit {");
            if !is_widget {
                i += 1;
                continue;
            }
            let mut depth = 0i32;
            let mut body = String::new();
            let mut j = i;
            loop {
                depth += lines[j].matches('{').count() as i32 - lines[j].matches('}').count() as i32;
                body.push_str(lines[j]);
                body.push('\n');
                j += 1;
                if depth <= 0 || j >= lines.len() {
                    break;
                }
            }
            assert!(
                body.contains("font-family: \"Inter\";"),
                "строка {} без Inter: {}",
                i + 1,
                start.trim()
            );
            if trimmed.starts_with("Text {") || trimmed.ends_with(": Text {") {
                checked += 1;
                if body.contains("letter-spacing:") {
                    let size = body
                        .split("font-size:")
                        .nth(1)
                        .and_then(|rest| rest.split("px").next())
                        .and_then(|n| n.trim().parse::<f32>().ok());
                    let weight = body
                        .split("font-weight:")
                        .nth(1)
                        .and_then(|rest| rest.split(';').next())
                        .and_then(|n| n.trim().parse::<u32>().ok())
                        .unwrap_or(400);
                    let spacing = body
                        .split("letter-spacing:")
                        .nth(1)
                        .and_then(|rest| rest.split("px").next())
                        .and_then(|n| n.trim().parse::<f32>().ok());
                    if let (Some(size), Some(spacing)) = (size, spacing) {
                        let want = INTER_TRACKING
                            .iter()
                            .find(|(s, w, _)| *s == size && *w == weight)
                            .map(|(_, _, v)| *v);
                        if let Some(want) = want {
                            assert!(
                                (spacing - want).abs() < 0.02,
                                "кегль {size} вес {weight}: трекинг {spacing}, надо {want}"
                            );
                        }
                    }
                }
            }
            i = j;
        }
        assert!(checked > 100, "проверено всего {checked} надписей");
    }

    /// Принцип 1: программа разворачивает кадр сама, кнопки ручного поворота быть не должно.
    #[test]
    fn ui_has_no_manual_rotate() {
        let ui = include_str!("../ui/app.slint");
        for bad in [
            "Повернуть",
            "повернуть",
            "Поверните",
            "поверните",
            "Поправьте",
            "поправьте",
            "выберите угол",
            "Выберите угол",
            "scan_rotate",
            "scan-rotate",
        ] {
            assert!(!ui.contains(bad), "в интерфейсе осталось ручное управление поворотом: {bad}");
        }
    }

    #[test]
    fn drag_to_world_and_persist_coordinates() {
        let mut t = neurocore::seed_territory();
        let mv = map_view(&t);
        let c = t.container("К01").unwrap().clone();
        let mx = mv.fx(c.x) as f64 + 0.05;
        let my = mv.fy(c.y) as f64 + 0.05;
        let nx = round1(mv.world_x(mx));
        let ny = round1(mv.world_y(my));
        assert!(t.set_container_position("К01", nx, ny));
        let moved = t.container("К01").unwrap();
        assert!(moved.x > c.x && moved.y > c.y);
        assert_eq!(moved.x, nx);
        assert_eq!(moved.y, ny);
    }

    #[test]
    fn ocr_draft_roundtrip() {
        let raw = encode_draft(" 2608 ", "14", " 12,5 ").expect("черновик сохраняется");
        assert_eq!(
            decode_draft(&raw),
            Some(("2608".to_string(), "14".to_string(), "12,5".to_string()))
        );
        // Пустая форма не создаёт черновик.
        assert_eq!(encode_draft(" ", "", "\t"), None);
        assert_eq!(decode_draft(""), None);
    }

    #[test]
    fn ocr_draft_cleared_after_save() {
        // После сохранения ролика черновик затирается пустой строкой,
        // поэтому при следующем запуске поля не восстанавливаются.
        let raw = encode_draft("2608", "14", "12,5").unwrap();
        assert!(decode_draft(&raw).is_some());
        assert_eq!(decode_draft(""), None, "после сохранения черновик пуст");
    }

    #[test]
    fn ui_roll_card_has_weight_field() {
        let ui = include_str!("../ui/app.slint");
        assert!(ui.contains("detail_weight"), "нет поля веса в карточке ролика");
        assert!(ui.contains("unit: \"кг\""), "вес без единицы измерения");
    }

    #[test]
    fn ui_tasks_have_search_and_incomplete_filter() {
        let ui = include_str!("../ui/app.slint");
        assert!(ui.contains("callback task_search_changed(string);"), "нет поиска по заданиям");
        assert!(ui.contains("root.task_filter_toggle()"), "нет переключателя фильтра");
        assert!(ui.contains("Показать только несобранные"), "нет подписи фильтра");
        assert!(ui.contains("root.tasks_count"), "нет строки «Показано N из M»");
        // Подпись в одну строку с полем поиска распирала ряд и ломала вёрстку.
        assert!(!ui.contains("Поиск по заданиям"), "подпись поиска вернулась в строку");
    }

    /// Вход в Google — одна кнопка, без режима эксперта и без полей ключей:
    /// кладовщик не должен ходить в Google Cloud Console.
    #[test]
    fn ui_google_login_needs_no_expert_mode_and_no_keys() {
        let ui = include_str!("../ui/app.slint");
        assert!(!ui.contains("Google client ID"), "поля client ID быть не должно");
        assert!(!ui.contains("Google client secret"), "поля client secret быть не должно");
        assert!(!ui.contains("cloud_google_save"), "сохранения ключей из UI быть не должно");
        let screen7 = ui
            .find("if (root.screen == 7) : VerticalLayout {")
            .expect("экран «Ещё»");
        let tail = &ui[screen7..];
        let login = tail.find("root.cloud_google_login()").expect("кнопка входа в Google");
        let expert = tail
            .find("if (root.expert) : VerticalLayout {")
            .expect("блок эксперта");
        assert!(login < expert, "вход в Google спрятан в режиме эксперта");
        assert!(ui.contains("cloud_google_logged"), "UI не знает, выполнен ли вход");
    }

    /// Длинные подписи в строках поиска распирали ряд и сдвигали вёрстку.
    #[test]
    fn ui_search_rows_have_no_long_labels() {
        let ui = include_str!("../ui/app.slint");
        assert!(!ui.contains("Поиск по роликам"), "подпись поиска роликов вернулась");
        assert!(!ui.contains("Text { text: \"Поиск\";"), "подпись поиска в выборе роликов вернулась");
    }

    #[test]
    fn route_badges_only_on_visible_floor() {
        let t = neurocore::territory::seed_territory();
        let loc = |c: &str| Location {
            container: c.to_string(),
            storage: StorageKind::Rack,
            section: 1,
            level: 1,
            note: String::new(),
        };
        let rolls = vec![
            ("A".to_string(), loc("К01")),
            ("B".to_string(), loc("К05")),
        ];
        let r = neurocore::route::build_route(&t, &rolls);
        let f1 = route_stop_badges(&t, &r, 1);
        let f2 = route_stop_badges(&t, &r, 2);
        assert_eq!(f1.len() + f2.len(), r.stops.len(), "остановка потерялась при делении по этажам");
        let upper: Vec<usize> = r
            .stops
            .iter()
            .filter(|s| s.level == 2)
            .map(|s| s.order)
            .collect();
        assert!(!upper.is_empty(), "в маршруте нет остановки 2 этажа");
        for o in upper {
            assert!(
                f2.iter().any(|(_, _, x)| *x == o),
                "остановка {o} 2 этажа не попала на 2 этаж"
            );
        }
        for (_, _, order) in f1.iter().chain(f2.iter()) {
            assert!(r.stops.iter().any(|s| s.order == *order), "номер {order} без остановки");
        }
    }

    /// QA 0.11.0, Minor m1: при пропаже маршрута лента шагов очищается.
    #[test]
    fn route_steps_cleared_when_route_gone() {
        let t = neurocore::territory::seed_territory();
        assert!(
            route_step_rows(&t, None).is_empty(),
            "без маршрута лента прошлого маршрута не должна оставаться"
        );
        let loc = Location {
            container: "К01".to_string(),
            storage: StorageKind::Rack,
            section: 1,
            level: 1,
            note: String::new(),
        };
        let r = neurocore::route::build_route(&t, &[("A".to_string(), loc)]);
        assert!(!route_step_rows(&t, Some(&r)).is_empty(), "маршрут дал пустую ленту");
    }

    /// Тело блока по его заголовку — до парной закрывающей скобки.
    /// Проводка проверяется по местам вызова: законная правка (комментарий, ещё один
    /// вызов, переименование переменной) не должна ронять тест (QA 0.12.0 раунд 2, m2).
    fn fn_body<'a>(src: &'a str, header: &str) -> &'a str {
        let start = src
            .find(header)
            .unwrap_or_else(|| panic!("нет блока: {header}"))
            + header.len();
        let mut depth = 1usize;
        for (i, ch) in src[start..].char_indices() {
            match ch {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return &src[start..start + i];
                    }
                }
                _ => {}
            }
        }
        panic!("блок не закрыт: {header}")
    }

    /// Код без комментариев и строковых литералов: скобка в подписи иначе сдвигает
    /// глубину вложенности (QA 0.12.0 раунд 7, n1). Символьные литералы не вырезаются:
    /// в проверяемых телах их нет, а апостроф встречается в временах жизни.
    fn code_only(src: &str) -> String {
        let mut out = String::with_capacity(src.len());
        let mut chars = src.chars().peekable();
        let mut in_str = false;
        while let Some(c) = chars.next() {
            if in_str {
                match c {
                    '\\' => {
                        chars.next();
                    }
                    '"' => in_str = false,
                    _ => {}
                }
                continue;
            }
            match c {
                '"' => in_str = true,
                '/' if chars.peek() == Some(&'/') => {
                    while let Some(&n) = chars.peek() {
                        if n == '\n' {
                            break;
                        }
                        chars.next();
                    }
                }
                _ => out.push(c),
            }
        }
        out
    }

    /// Глубина вложенности каждого вызова: 0 — прямо в теле функции, 1 — внутри `if`.
    /// Проверяется, что вызов ровно один и стоит на ожидаемой глубине
    /// (QA 0.12.0 раунды 6–7, m1/m2).
    fn call_depths(body: &str, needle: &str) -> Vec<usize> {
        let code = code_only(body);
        let mut depths = Vec::new();
        let mut from = 0;
        while let Some(off) = code[from..].find(needle) {
            let at = from + off;
            let mut depth: usize = 0;
            for ch in code[..at].chars() {
                match ch {
                    '{' => depth += 1,
                    '}' => depth = depth.saturating_sub(1),
                    _ => {}
                }
            }
            depths.push(depth);
            from = at + needle.len();
        }
        depths
    }

    /// Текст без учёта пробелов и переносов: проверки проводки не должны зависеть от
    /// того, как расставил отступы rustfmt или где прошла строка (QA 0.12.0, раунд 3, n3).
    fn squash(text: &str) -> String {
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// QA 0.11.1, Major M1: очистка ленты должна работать на всех путях, а не только
    /// в ветке `None` функции, которую зовут под условием `route.is_some()`.
    /// Функциональный тест выше проверяет чистую функцию, этот — проводку.
    #[test]
    fn route_clearing_is_wired_on_all_paths() {
        let src = include_str!("lib.rs");
        // Строки собираются из частей: иначе тест находит сам себя в исходнике.
        let join = |parts: &[&str]| parts.concat();
        assert!(
            !src.contains(&join(&["if st.", "route.is_some() {"])),
            "refresh_route снова вызывается под условием: очистка ленты не сработает"
        );
        assert!(
            src.contains(&join(&["self.refresh_route();", "\n        self.refresh_confirm_labels();"])),
            "refresh_all_inner должен звать refresh_route безусловно"
        );
        let clear = join(&["self.clear_", "route_ui();"]);
        for owner in [
            "fn refresh_route(&self) {",
            "fn drop_open_route(&mut self, why: &str) {",
        ] {
            assert!(
                fn_body(&src, owner).contains(&clear),
                "очистка экрана маршрута должна идти из {owner}"
            );
        }
        let drop = join(&["self.drop_", "open_route("]);
        for owner in [
            "fn refresh_open_route(&mut self) {",
            "fn after_territory_change(&mut self) -> RouteAfterEdit {",
        ] {
            assert!(
                fn_body(&src, owner).contains(&drop),
                "маршрут убирается после правки схемы и после «Забрал» последнего ролика: {owner}"
            );
        }
        assert!(
            !fn_body(&src, "fn drop_open_route(&mut self, why: &str) {").contains(&drop),
            "drop_open_route не должен вызывать сам себя"
        );
        // Прогресс анимации сбрасывается только в restart_anim: вместе с ним уходит и
        // память этажа. Иначе новый маршрут открывается на этаже прошлого (QA 0.12.0, M1).
        let progress = join(&["self.state.anim_t = ", "0.0;"]);
        assert_eq!(
            src.matches(&progress).count(),
            1,
            "прогресс анимации сбрасывается только в restart_anim"
        );
        let restart = join(&["s.restart_", "anim();"]);
        for owner in [
            "ui.on_task_route_map(move |tid| {",
            "ui.on_task_route(move || {",
            "ui.on_route_build_selected(move || {",
            "ui.on_territory_reset(move || {",
            "ui.on_import_json(move || {",
        ] {
            assert!(
                fn_body(&src, owner).contains(&restart),
                "вход в маршрут {owner} должен начинать показ через restart_anim"
            );
        }
        // Внутри restart_anim сбрасываются и прогресс, и память этажа.
        let body = fn_body(&src, "fn restart_anim(&mut self) {");
        assert!(
            body.contains(&join(&["self.state.anim_t = ", "0.0;"]))
                && body.contains(&join(&["self.state.anim_floor_auto = ", "0;"])),
            "restart_anim должен сбрасывать прогресс и этаж анимации вместе"
        );
        // Перетаскивание контейнера и правки схемы идут одним путём: иначе после
        // неудачной пересборки старый маршрут остаётся (QA 0.12.0, m2).
        let path = join(&["s.after_", "territory_change()"]);
        assert!(
            fn_body(&src, "ui.on_map_box_drag_end(move |id, mx, my| {").contains(&path),
            "перетаскивание контейнера идёт через after_territory_change"
        );
        assert!(
            src.matches(&path).count() >= 8,
            "все правки схемы идут через after_territory_change"
        );
        // Правка схемы перерисовывает карту при любом решении по маршруту: иначе
        // перетаскивание контейнера без маршрута оставляет его на старом месте
        // (QA 0.12.0 раунд 2, M1). Проверяется место вызова: перерисовка стоит до
        // ветки `Keep`, а не внутри неё (QA 0.12.0 раунд 3, M1).
        let body = squash(fn_body(
            &code_only(&src),
            "fn after_territory_change(&mut self) -> RouteAfterEdit {",
        ));
        // Порядок, а не дословный текст: перерисовка карты стоит до ветки `Keep`
        // (QA 0.12.0 раунд 3, M1), иначе она снова станет «только при маршруте».
        let redraw_at = body.find(&join(&["map_needs_", "redraw("])).expect("нет решения о карте");
        let visible_at = body
            .find(&join(&["map_", "on_screen("]))
            .expect("нет проверки видимости карты");
        let map_at = body.find(&join(&["self.", "refresh_map();"])).expect("нет перерисовки карты");
        let keep_at = body
            .find(&join(&["RouteAfterEdit::", "Keep"]))
            .expect("нет ветки Keep");
        assert!(
            redraw_at < visible_at && visible_at < map_at && map_at < keep_at,
            "правка схемы перерисовывает карту при любом решении по маршруту, кроме Drop"
        );
        // Список проходов обновляется всегда и до решения о карте: он нужен экрану
        // расстояний, где карты нет (QA 0.12.0 раунды 4–5, M1).
        let edges_at = body
            .find(&join(&["self.", "refresh_edges();"]))
            .expect("нет обновления списка проходов");
        assert!(
            edges_at < redraw_at,
            "правка расстояний обновляет список проходов независимо от карты"
        );
        assert_eq!(
            call_depths(&body, &join(&["self.", "refresh_edges();"])),
            vec![0],
            "список проходов обновляется в теле функции, без условий"
        );
        assert_eq!(
            call_depths(&body, &join(&["self.", "refresh_map();"])),
            vec![1],
            "карта перерисовывается один раз и под условием решения и видимости"
        );
        // Один проход узлов на перерисовку карты (QA 0.12.0 раунд 2, m1).
        let map_body = squash(fn_body(&code_only(&src), "fn refresh_map(&self) {"));
        assert!(
            map_body.contains(&join(&["self.", "refresh_edges();"])),
            "перерисовка карты обновляет и список проходов"
        );
        assert_eq!(
            map_body.matches(&join(&["refresh_", "anim(&"])).count(),
            1,
            "перерисовка карты перерисовывает анимацию один раз"
        );
        assert!(
            !map_body.contains(&join(&["refresh_anim(&self.route_", "nodes()"])),
            "перерисовка карты не собирает узлы повторно для анимации"
        );
        assert_eq!(
            map_body.matches(&join(&["route_", "nodes()"])).count(),
            1,
            "перерисовка карты собирает узлы маршрута один раз"
        );
        // Причина в подписи маршрута — своя для каждого пути.
        assert!(
            src.contains("Маршрут не построен: схема изменилась")
                && src.contains("Маршрут не построен: в нём не осталось роликов"),
            "подпись маршрута говорит, почему он убран"
        );
    }

    /// QA 0.11.1 раунд 3, Nit 3: правка схемы, после которой маршрут не пересобирается,
    /// не должна оставлять прежний маршрут на экране.
    ///
    /// Отказ пересборки (`Drop`) сегодня недостижим: `rebuild_route` возвращает `false`
    /// только когда источника нет, а источник живёт вместе с маршрутом (QA 0.12.0, m2).
    /// Ветка оставлена страховкой на будущие источники маршрута и проверяется как
    /// чистая функция.
    #[test]
    fn route_after_edit_drops_route_that_cannot_be_rebuilt() {
        assert_eq!(route_after_edit(false, false), RouteAfterEdit::Nothing);
        assert_eq!(
            route_after_edit(false, true),
            RouteAfterEdit::Keep,
            "маршрут появился — его надо показать, а не оставить в состоянии без экрана"
        );
        assert_eq!(route_after_edit(true, true), RouteAfterEdit::Keep);
        assert_eq!(
            route_after_edit(true, false),
            RouteAfterEdit::Drop,
            "маршрут без пересборки останется на экране"
        );
    }

    /// QA 0.11.1 раунд 3, Nit 1: содержимое очистки проверяется функционально,
    /// а не по тексту исходника.
    #[test]
    fn cleared_route_view_has_no_steps_and_no_task() {
        let t = neurocore::territory::seed_territory();
        let (steps, title, task_id) = cleared_route_view(&t);
        assert!(steps.is_empty(), "лента шагов прошлого маршрута осталась");
        assert_eq!(title, "Маршрут");
        assert_eq!(task_id, "", "номер задания прошлого маршрута остался");
    }

    /// QA 0.11.0, n2: карта сама переходит на этаж текущего шага анимации.
    #[test]
    fn anim_floor_follows_the_step() {
        let seg = |frac, floor_a, floor_b| AnimSeg {
            pos: (0.0, 0.0),
            idx: 1,
            frac,
            floor_a,
            floor_b,
        };
        assert_eq!(anim_floor(&seg(0.9, 1, 1)), 1, "обычный отрезок первого этажа");
        assert_eq!(
            anim_floor(&seg(0.2, 1, 2)),
            1,
            "первая половина лестницы — нижний этаж"
        );
        assert_eq!(
            anim_floor(&seg(0.7, 1, 2)),
            2,
            "вторая половина лестницы — верхний этаж"
        );
        assert_eq!(anim_floor(&seg(0.3, 2, 1)), 2, "спуск начинается на втором");
        assert_eq!(anim_floor(&seg(0.6, 2, 1)), 1, "спуск кончается на первом");
    }

    /// Ручные кнопки этажа остаются: выбор руками держится до смены этажа в анимации.
    #[test]
    fn manual_floor_choice_survives_until_the_animation_changes_floor() {
        assert_eq!(follow_floor(1, 0), Some(1), "первый тик переводит карту");
        assert_eq!(follow_floor(1, 1), None, "этаж тот же — выбор руками не трогаем");
        assert_eq!(follow_floor(2, 1), Some(2), "анимация ушла на второй этаж");
    }

    #[test]
    fn map_floor_follows_animation_on_both_entries() {
        let src = include_str!("lib.rs");
        let join = |parts: &[&str]| parts.concat();
        let call = format!("{}{}", "s.follow_", "anim_floor(seg.as_ref())");
        for owner in ["ui.on_anim_tick(move || {", "ui.on_anim_toggle(move || {"] {
            let body = squash(fn_body(&src, owner));
            assert!(
                body.contains(&call),
                "этаж должен следовать за анимацией: {owner}"
            );
            // Смена этажа уже перерисовала карту: второй перерисовки быть не должно.
            let once = squash(&join(&[
                &format!("if !{call} {{ s.refresh_"),
                "anim(&",
            ]));
            assert!(
                body.contains(&once),
                "анимация перерисовывается один раз за тик: {owner}"
            );
        }
        let seg_body = squash(fn_body(
            &code_only(&src),
            "fn follow_anim_floor(&mut self, seg: Option<&AnimSeg>) -> bool {",
        ));
        let step_at = seg_body.find(&join(&["anim_floor_", "step("])).expect("нет шага этажа");
        let floor_at = seg_body
            .find(&join(&["self.state.map_", "floor ="]))
            .expect("этаж карты не ставится");
        let redraw_at = seg_body
            .find(&join(&["self.", "refresh_map();"]))
            .expect("карта не перерисовывается");
        assert!(
            step_at < floor_at && floor_at < redraw_at,
            "после смены этажа карту нужно перерисовать"
        );
        assert_eq!(
            call_depths(&seg_body, &join(&["self.", "refresh_map();"])),
            vec![1],
            "карта перерисовывается один раз и только при смене этажа"
        );
    }

    /// QA 0.12.0 раунд 4, m1: карта перерисовывается только когда этаж сменился, иначе
    /// она пересобиралась бы на каждом тике.
    #[test]
    fn anim_floor_step_redraws_only_on_floor_change() {
        assert_eq!(anim_floor_step(1, 0, 1), (1, false), "этаж уже показан");
        assert_eq!(anim_floor_step(1, 1, 1), (1, false), "повторный тик того же этажа");
        assert_eq!(anim_floor_step(2, 1, 1), (2, true), "анимация ушла на второй этаж");
        assert_eq!(anim_floor_step(1, 1, 2), (1, false), "выбор руками держится");
        assert_eq!(anim_floor_step(2, 1, 2), (2, false), "этаж тот же — не перерисовываем");
    }

    /// Ячейка кучи: отсек и полка нулевые, иначе «Забрать всё» не нашло бы ролики.
    #[test]
    fn cell_location_follows_container_kind() {
        let rack = cell_location_for("K01", true, 3, 2);
        assert_eq!(rack.container, "K01");
        assert_eq!(rack.storage, StorageKind::Rack);
        assert_eq!((rack.section, rack.level), (3, 2));
        let pile = cell_location_for("K02", false, 3, 2);
        assert_eq!(pile.storage, StorageKind::Pile);
        assert_eq!(
            (pile.section, pile.level),
            (0, 0),
            "у кучи отсек и полка нулевые, иначе ролики не найдутся"
        );
    }

    /// После «Забрать всё» экран контейнера пересобирается: без этого счётчик
    /// невыданных не обновится и кнопка останется видимой.
    #[test]
    fn after_change_refreshes_container_view() {
        let src = include_str!("lib.rs");
        let code = code_only(&src);
        let body = squash(fn_body(&code, "fn after_change(&mut self) {"));
        let refresh = ["self.refresh_", "container_view();"].concat();
        let guard = ["if screen == 10 {", " ", &refresh].concat();
        assert!(
            body.contains(&guard),
            "after_change обязан обновлять экран контейнера (10): {body}"
        );
        assert!(
            body.contains(&["self.refresh_", "all();"].concat()),
            "общий пересчёт экранов тоже нужен"
        );
    }

    #[test]
    fn cell_take_all_is_wired_to_the_cell_screen() {
        let join = |parts: &[&str]| parts.concat();
        let src = include_str!("lib.rs");
        let body = squash(fn_body(&code_only(&src), "fn take_cell_all(&mut self) {"));
        assert!(body.contains(&join(&["self.state.board.take_", "cell(&at, now)"])), "забирает ролики ячейки");
        assert!(body.contains(&join(&["self.state.record_", "take(u.clone())"])), "шаг отмены в стек");
        assert!(body.contains(&join(&["self.", "after_change();"])), "экран обновляется");
        assert!(body.contains("cell_location()"), "место берётся из открытой ячейки");
        let ui = include_str!("../ui/app.slint");
        assert!(ui.contains("callback cell_take_all();"), "кнопка есть в разметке");
        let label = join(&["label: \"Забрать", " всё\""]);
        let screen9 = ui.find("if (root.screen == 9)").expect("экран мастера");
        let screen10 = ui.find("if (root.screen == 10)").expect("экран контейнера");
        let screen11 = ui.find("if (root.screen == 11)").expect("экран выбора роликов");
        let buttons: Vec<usize> = ui.match_indices(&label).map(|(pos, _)| pos).collect();
        assert_eq!(buttons.len(), 2, "стеллаж и куча");
        for pos in &buttons {
            assert!(
                *pos > screen10 && *pos < screen11,
                "кнопка «Забрать всё» должна стоять на экране контейнера (10), а не на мастере (9)"
            );
        }
        assert!(
            !ui[screen9..screen10].contains(&label),
            "на экране мастера кнопки быть не должно: он работает с picker_*, а не с открытой ячейкой"
        );
        assert!(
            ui.contains(&join(&["if (root.cell_open_count > 0) : MiniBtn { ", &label])),
            "кнопка стеллажа показывается по числу невыданных роликов ячейки"
        );
        assert!(
            ui.contains(&join(&["if (root.pile_open_count > 0) : MiniBtn { ", &label])),
            "кнопка кучи показывается по числу невыданных роликов контейнера"
        );
        // Кнопки живут каждая в своей ветке: кнопка кучи внутри ветки стеллажа
        // оставила бы контейнер-кучу без «Забрать всё».
        let screen = &ui[screen10..screen11];
        let rack_branch = screen
            .rfind("if (root.rack_is_rack) : VerticalLayout {")
            .expect("ветка стеллажа");
        let pile_branch = screen
            .rfind("if (!root.rack_is_rack) : VerticalLayout {")
            .expect("ветка кучи");
        assert!(rack_branch < pile_branch, "ветки перепутаны местами");
        let rack_btn = screen
            .find(&join(&["if (root.cell_open_count > 0) : MiniBtn { ", &label]))
            .expect("кнопка стеллажа");
        let pile_btn = screen
            .find(&join(&["if (root.pile_open_count > 0) : MiniBtn { ", &label]))
            .expect("кнопка кучи");
        assert!(
            rack_branch < rack_btn && rack_btn < pile_branch,
            "кнопка стеллажа уехала из своей ветки"
        );
        assert!(pile_btn > pile_branch, "кнопка кучи уехала из ветки кучи");
        assert!(src.contains(&join(&["ui.on_cell_", "take_all(move ||"])), "обработчик подключён");
    }

    /// Счётчики кнопки — поведение, а не текст исходника: стеллаж считает ячейку,
    /// куча — контейнер, выданные ролики не считаются.
    #[test]
    fn open_counts_follow_the_cell_kind() {
        let mut b = Board {
            rolls: neurocore::board::demo_rolls(1_700_000_000),
            tasks: Vec::new(),
            history: Vec::new(),
            territory: neurocore::territory::seed_territory(),
            next_roll: 100,
            next_task: 1,
            next_history: 1,
        };
        let rack_at = b
            .rolls
            .iter()
            .map(|r| r.location.clone())
            .find(|l| l.storage == StorageKind::Rack)
            .expect("демо-ролик на стеллаже");
        let (cell, pile) = cell_open_counts(&b, &rack_at);
        assert!(cell > 0, "ячейка стеллажа не посчитана");
        assert_eq!(pile, 0, "у стеллажа нет счётчика кучи");
        let pile_at = b
            .rolls
            .iter()
            .map(|r| r.location.clone())
            .find(|l| l.storage == StorageKind::Pile)
            .expect("демо-ролик в куче");
        let (cell, pile) = cell_open_counts(&b, &pile_at);
        assert_eq!(cell, 0, "у кучи нет счётчика ячейки");
        assert!(pile > 0, "куча не посчитана");
        // Выданный ролик из счётчика уходит: «Забрать всё» его уже не возьмёт.
        let before = pile;
        let id = b.rolls_in_cell(&pile_at)[0].clone();
        b.take_roll(&id, 1_700_000_100).expect("ролик выдан");
        assert_eq!(cell_open_counts(&b, &pile_at).1, before - 1, "выданный не считается");
    }

    /// Список ячейки и счётчик кнопки — из одного признака: ролик со стеллажа в
    /// контейнере-куче не показывается как «в куче» и не попадает в счётчик.
    #[test]
    fn pile_list_matches_pile_count() {
        let mut b = Board {
            rolls: neurocore::board::demo_rolls(1_700_000_000),
            tasks: Vec::new(),
            history: Vec::new(),
            territory: neurocore::territory::seed_territory(),
            next_roll: 100,
            next_task: 1,
            next_history: 1,
        };
        let pile_at = b
            .rolls
            .iter()
            .map(|r| r.location.clone())
            .find(|l| l.storage == StorageKind::Pile)
            .expect("демо-ролик в куче");
        let listed = cell_rolls(&b, &pile_at).len();
        assert!(listed > 0, "куча пустая: тест ничего не проверяет");
        // Чужой ролик кладём в тот же контейнер, но на «стеллаж».
        let outsider = b
            .rolls
            .iter()
            .position(|r| r.location.container != pile_at.container)
            .expect("есть ролик в другом контейнере");
        b.rolls[outsider].location = Location {
            container: pile_at.container.clone(),
            storage: StorageKind::Rack,
            section: 1,
            level: 1,
            note: String::new(),
        };
        assert_eq!(cell_rolls(&b, &pile_at).len(), listed, "ролик со стеллажа попал в кучу");
        let count = b.rolls_in_cell(&pile_at).len() as i32;
        assert_eq!(cell_open_counts(&b, &pile_at).1, count, "счётчик разошёлся с ядром");
        assert!(
            cell_rolls(&b, &pile_at).len() >= count as usize,
            "в списке не меньше роликов, чем берёт «Забрать всё»"
        );
    }

    /// Штрихкод с этикетки: код читается кадром камеры до облака и локального OCR,
    /// ролик ищется ядром, кнопка ведёт в его ячейку.
    #[test]
    fn barcode_is_read_before_cloud_and_ocr() {
        use crate::test_util::body_of;
        let src = include_str!("scanner.rs");
        let frame = body_of(src, "on_ocr_frame: Box::new(move |rgb, w, h| {");
        let code = frame
            .find("barcode_scan::read_code")
            .expect("штрихкод не читается в обработчике кадра");
        let cloud = frame
            .find("cloud_ocr::begin_auto()")
            .expect("авто-облако в обработчике кадра");
        let local = frame.find("ocr_prev.submit_camera").expect("локальный OCR");
        assert!(
            code < cloud && code < local,
            "штрихкод должен читаться до облака и OCR: он не ждёт распознавания текста"
        );

        let lib = include_str!("lib.rs");
        let show = body_of(lib, "fn show_barcode(&mut self, code: String) {");
        assert!(
            show.contains("neurocore::barcode::lookup"),
            "ролик ищется ядром, а не копией фильтра в приложении"
        );
        assert!(
            show.contains("set_scan_code_found(true)") && show.contains("set_scan_code_found(false)"),
            "оба исхода поиска должны быть видны на экране"
        );
        let open = body_of(lib, "fn open_barcode_cell(&mut self) {");
        assert!(
            open.contains("open_container_view(&container, 12)"),
            "кнопка ведёт в схему контейнера и помнит, что пришли со сканера"
        );
        assert!(
            open.contains("browse_section = section") && open.contains("browse_level = level"),
            "ячейка ролика должна открыться выбранной"
        );
        let wire = body_of(lib, "fn wire(c: &Rc<RefCell<Controller>>) {");
        assert!(wire.contains("ui.on_barcode_found("), "колбэк камеры не подключён");
        assert!(wire.contains("ui.on_scan_code_open("), "кнопка «Открыть ячейку» не подключена");
    }

    /// Блок штрихкода: код, подсказка и кнопка перехода — только когда ролик найден.
    #[test]
    fn barcode_block_shows_code_and_open_button() {
        let src = include_str!("../ui/app.slint");
        assert!(src.contains("callback barcode_found(string);"), "нет колбэка от камеры");
        assert!(src.contains("callback scan_code_open();"), "нет колбэка кнопки");
        let block = src
            .find("if (root.scan_code != \"\") : Rectangle {")
            .expect("нет блока штрихкода на экране сканера");
        let tail = &src[block..];
        let text = tail.find("\"Штрихкод \" + root.scan_code").expect("код не показан");
        let button = tail
            .find("if (root.scan_code_found) : BigBtn {")
            .expect("кнопка не привязана к найденному ролику");
        assert!(text < button, "сначала код и подсказка, потом кнопка");
        assert!(
            tail[button..].contains("root.scan_code_open();"),
            "кнопка не зовёт переход к ячейке"
        );
    }

    /// Ограничение отсека и полки — в одном месте: из него берут место и интерфейс,
    /// и действия. Иначе кнопка считает одну ячейку, а «Забрать всё» берёт другую.
    #[test]
    fn cell_location_is_clamped_by_container() {
        let t = neurocore::territory::seed_territory();
        let rack = t
            .containers
            .iter()
            .find(|c| c.kind.has_racks())
            .expect("на схеме есть стеллаж");
        let far = cell_location_in(rack, 99, 99);
        assert_eq!(far.storage, StorageKind::Rack);
        assert_eq!(far.section, rack.bays(), "отсек за схемой не принимаем");
        assert_eq!(far.level as u32, rack.shelf_count(), "полка за схемой не принимаем");
        let zero = cell_location_in(rack, 0, 0);
        assert_eq!((zero.section, zero.level), (1, 1), "нули поднимаются до первой ячейки");
        let pile = t
            .containers
            .iter()
            .find(|c| !c.kind.has_racks())
            .expect("на схеме есть куча");
        let at = cell_location_in(pile, 5, 7);
        assert_eq!(at.storage, StorageKind::Pile);
        assert_eq!((at.section, at.level), (0, 0), "у кучи отсек и полка нулевые");
    }

    #[test]
    fn edge_rows_describe_every_passage() {
        let mut t = neurocore::territory::seed_territory();
        assert!(!t.edges.is_empty(), "в схеме есть проходы");
        t.edges[0].closed = true;
        let rows = edge_rows(&t);
        assert_eq!(rows.len(), t.edges.len(), "по строке на каждый проход");
        assert!(rows[0].3, "закрытый проход так и показан");
        for (row, e) in rows.iter().zip(t.edges.iter()) {
            assert_eq!(row.0, e.id, "id прохода");
            assert!(row.1.contains(&e.id) || !e.label.is_empty(), "подпись с названием");
            assert!(!row.2.is_empty(), "расстояние не пустое");
            assert_eq!(row.3, e.closed, "закрыт или открыт: {}", e.id);
        }
    }

    /// QA 0.12.0 раунд 3, M1: решение о перерисовке карты — чистая функция, поэтому
    /// проверяется на всех значениях, а не по наличию вызова в теле обработчика.
    #[test]
    fn map_redraw_decision_covers_all_verdicts() {
        assert!(map_needs_redraw(RouteAfterEdit::Nothing), "правка без маршрута");
        assert!(map_needs_redraw(RouteAfterEdit::Keep), "маршрут остался прежним");
        assert!(
            !map_needs_redraw(RouteAfterEdit::Drop),
            "убранный маршрут уже перерисовал drop_open_route"
        );
        assert!(map_on_screen(6), "карта видна на экране карты");
        assert!(map_on_screen(SCREEN_MAP_EDIT), "и в редакторе схемы");
        assert!(!map_on_screen(8), "на экране расстояний карты нет");
        assert!(!map_on_screen(5), "на экране маршрута карты нет");
    }

    /// QA 0.12.0, m1: маркер «человечка» виден только на своём этаже. После ручного
    /// переключения этажа белая точка висела на чужом этаже без линии отрезка.
    #[test]
    fn anim_marker_hidden_on_another_floor() {
        let src = include_str!("lib.rs");
        let body = fn_body(
            &src,
            "fn refresh_anim(&self, nodes: &[(String, f64, f64)], seg: Option<&AnimSeg>) {",
        );
        let set = format!("{}{}", "ui.set_anim_", "marker_on(seg.visible_on(floor));");
        assert!(body.contains(&set), "видимость маркера задаётся этажом отрезка");
        let clear = format!("{}{}", "ui.set_anim_", "marker_on(false);");
        assert!(body.contains(&clear), "без отрезка маркер скрывается");
        let slint = include_str!("../ui/app.slint");
        let cond = format!("{}{}", "root.anim_on && root.anim_", "marker_on && root.anim_label");
        assert!(slint.contains(&cond), "разметка карты должна учитывать видимость маркера");
    }

    /// QA 0.11.0, Nit n3: подсветка отрезка и подпись лестницы считаются чистой функцией.
    #[test]
    fn anim_segment_highlights_only_visible_floor() {
        let t = neurocore::territory::seed_territory();
        let nodes = vec![
            ("W".to_string(), 0.0, 0.0),
            ("E1".to_string(), 100.0, 0.0),
            ("SB".to_string(), 200.0, 0.0),
            ("ST".to_string(), 200.0, 50.0),
            ("E5".to_string(), 300.0, 50.0),
        ];
        let lower = anim_segment(&nodes, &t, 0.1).expect("отрезок первого этажа");
        assert_eq!(lower.idx, 0);
        assert!(!lower.is_stairs());
        assert!(lower.visible_on(1), "отрезок 1 этажа виден на 1 этаже");
        assert!(!lower.visible_on(2), "отрезок 1 этажа не виден на 2 этаже");

        let stairs = anim_segment(&nodes, &t, 0.7).expect("отрезок лестницы");
        assert!(stairs.is_stairs(), "лестница: 1 → 2 этаж");
        assert_eq!((stairs.floor_a, stairs.floor_b), (1, 2));
        assert!(stairs.visible_on(1) && stairs.visible_on(2), "лестница видна на обоих этажах");

        let upper = anim_segment(&nodes, &t, 0.95).expect("отрезок второго этажа");
        assert_eq!(upper.idx, 3);
        assert!(!upper.visible_on(1), "отрезок 2 этажа не виден на 1 этаже");
        assert!(upper.visible_on(2));
        assert!(anim_segment(&nodes, &t, 0.0).is_some(), "начало пути");
        assert!(anim_segment(&nodes[..1], &t, 0.5).is_none(), "одной точки мало");
    }

    #[test]
    fn node_floor_reads_stairs_and_entrance() {
        let t = neurocore::territory::seed_territory();
        let top = t
            .nodes
            .iter()
            .find(|n| n.kind == NodeKind::StairsTop)
            .expect("нет верха лестницы");
        assert_eq!(node_floor(&t, &top.id), 2);
        let bottom = t
            .nodes
            .iter()
            .find(|n| n.kind == NodeKind::StairsBottom)
            .expect("нет низа лестницы");
        assert_eq!(node_floor(&t, &bottom.id), 1);
        let c2 = t
            .containers
            .iter()
            .find(|c| c.level == 2)
            .expect("нет контейнера 2 этажа");
        assert_eq!(node_floor(&t, &c2.entrance_node), 2);
    }

    #[test]
    fn ui_route_ribbon_and_map_stops() {
        let ui = include_str!("../ui/app.slint");
        assert!(ui.contains("Лента маршрута"), "нет ленты шагов на экране маршрута");
        assert!(ui.contains("for st in root.route_steps"), "лента не рисуется");
        assert!(
            ui.contains("seg_cmds: root.anim_seg_cmds;"),
            "подсветка отрезка не передаётся на карту"
        );
        assert!(
            ui.contains("floor_text: root.map_floor_text;"),
            "подпись этажа не передаётся на карту"
        );
        assert!(
            ui.contains("stops: root.map_stops;"),
            "номера остановок не передаются на карту"
        );
        assert!(ui.contains("for s in root.stops"), "нет номеров остановок на карте");
    }

    #[test]
    fn login_failure_lands_on_google_screen() {
        let needle = format!("set_google_error(google_ocr::short_login_error(&{}).into());", "e");
        assert!(
            include_str!("lib.rs").contains(&needle),
            "ошибка входа не передаётся на экран"
        );
        let screen = format!("self.ui.set_screen({});", "SCREEN_ASK_GOOGLE");
        assert!(
            include_str!("lib.rs").contains(&screen),
            "после ошибки экран входа не открывается"
        );
    }

    #[test]
    fn login_exchange_waits_for_foreground() {
        let src = include_str!("lib.rs");
        let resume = format!("google_ocr::set_foreground({})", "true");
        let pause = format!("google_ocr::set_foreground({})", "false");
        assert!(src.contains(&resume), "Resume не включает передний план");
        assert!(src.contains(&pause), "Pause не выключает передний план");
        let poll = format!("google_ocr::poll_login(&cfg.{})", "google");
        assert!(src.contains(&poll), "таймер не запускает обмен кода");
    }

    #[test]
    fn google_error_is_cleared_on_every_exit() {
        let src = include_str!("lib.rs");
        let clear = format!("set_google_error(\"{}\".into());", "");
        // Окно — до конца обработчика: в нём обязана быть строка очистки, иначе
        // старая ошибка висит на экране после отказа, выхода или новой попытки.
        for (handler, window) in [
            ("on_cloud_ask_no", 420),
            ("on_cloud_google_logout", 420),
            ("on_cloud_google_login", 900),
        ] {
            let at = src.find(handler).expect("обработчик на месте");
            let tail = &src[at..(at + window).min(src.len())];
            assert!(tail.contains(&clear), "ошибка входа не стирается в {handler}");
        }
    }

    #[test]
    fn ui_shows_google_error_where_there_is_room() {
        let ui = include_str!("../ui/app.slint");
        assert!(
            ui.contains("in-out property <string> google_error"),
            "нет свойства для ошибки входа"
        );
        assert_eq!(
            ui.matches("if (root.google_error != \"\")").count(),
            2,
            "ошибка должна быть и в настройках, и на экране входа"
        );
        assert_eq!(
            ui.matches("text: root.google_error; color: #FFC2B4; font-size: 14px; wrap: word-wrap;")
                .count(),
            2,
            "текст ошибки без переноса обрежется на одном из двух экранов"
        );
        // Верхняя строка: 44 px высоты, 12 px шрифт, overflow: elide — длинные
        // сообщения туда не пишем.
        let header = ui.find("text: root.status_line;").expect("верхняя строка");
        let tail = &ui[header..(header + 400).min(ui.len())];
        assert!(tail.contains("overflow: elide"), "верхняя строка должна обрезаться");
        assert!(tail.contains("font-size: 12px"), "шрифт верхней строки изменился");
    }

    #[test]
    fn ui_has_route_anim_from_task() {
        let ui = include_str!("../ui/app.slint");
        // Окно задания: маршрут этого задания открывается на карте (анимация).
        assert!(ui.contains("callback task_route_map(string);"), "нет входа на карту из задания");
        assert!(
            ui.contains("root.task_route_map(root.task_id)"),
            "кнопка «Маршрут на карте» не передаёт задание"
        );
        // Карточка задания в списке заданий тоже ведёт на карту.
        assert!(ui.contains("root.task_route_map(t.id)"), "из списка заданий нет маршрута на карте");
        // Принцип 5: вход есть из всех окон с заданием — 3, 4, 5 и 11.
        // Окна 4 и 11 передают `task_id`, окно 5 — `route_task_id` показанного маршрута.
        assert_eq!(
            ui.matches("root.task_route_map(root.task_id)").count(),
            2,
            "кнопка маршрута нужна в окне задания (4) и в «Роликах для задания» (11)"
        );
        assert_eq!(
            ui.matches("root.task_route_map(root.route_task_id)").count(),
            1,
            "в окне 5 маршрут открывается для показанного задания"
        );
    }

    #[test]
    fn parse_limit_reports_non_numeric() {
        assert_eq!(parse_limit(""), Ok(None));
        assert_eq!(parse_limit("  "), Ok(None));
        assert_eq!(parse_limit(" 3 "), Ok(Some(3)));
        assert!(parse_limit("abc").is_err(), "нечисловой текст — ошибка для пользователя");
    }

    #[test]
    fn ui_route_screen_uses_its_own_task() {
        let ui = include_str!("../ui/app.slint");
        assert!(
            ui.contains("root.task_route_map(root.route_task_id)"),
            "окно 5 должно открывать маршрут показанного задания"
        );
    }

    #[test]
    fn map_from_route_screen_keeps_route_back() {
        let code = include_str!("lib.rs");
        let start = code.find("ui.on_task_route_map").expect("обработчик маршрута на карте");
        let end = code[start..]
            .find("ui.on_map_back")
            .map(|i| start + i)
            .expect("обработчик возврата с карты");
        assert!(
            !code[start..end].contains("route_back_screen ="),
            "открытие карты не должно затирать возврат окна 5 — иначе тупик"
        );
    }

    /// Иконки капсулы масштабируются от её ширины: иначе на 360 pt они вылезают.
    #[test]
    fn ui_dock_scales_with_width() {
        let ui = include_str!("../ui/app.slint");
        assert!(
            ui.contains("property <float> s: root.width / 376.7px;"),
            "капсула должна считать масштаб от ширины"
        );
        // Доли сняты по телу плиток на строке без глифов (y=2550): плитка
        // 978…1187 = 210 px, поле 54 px, зазор 84.5 px при капсуле 1201.5 px.
        assert!(
            ui.contains("property <length> tile: root.width * 0.1748;"),
            "плитка — 0.1748 ширины капсулы (210 px эталона при капсуле 1201.5 px)"
        );
        assert!(ui.contains("property <length> pad: root.width * 0.0445;"), "поле 0.0445 ширины");
        assert!(ui.contains("property <length> gap: root.width * 0.0706;"), "зазор 0.0706 ширины");
        assert!(
            ui.contains("out property <float> dock_tile_pt: (root.dock_w / 1px) * 0.1748;"),
            "растр плитки — 0.1748 ширины капсулы, как у эталона"
        );
    }

    /// Кадр может быть другого размера, чем окно: область капсулы пересчитывается
    /// через отношение размеров, иначе на части устройств стекло «съезжает».
    #[test]
    fn dock_region_пересчитывается_в_пиксели_кадра() {
        let geom = (24.5, 696.3, 341.0, 92.0);
        let r = glass::region_px(geom, 2.625, (1080, 2340), (1080, 2340));
        assert!((r.x - 24.5 * 2.625).abs() < 0.01, "x {}", r.x);
        assert!((r.width - 341.0 * 2.625).abs() < 0.01, "ширина {}", r.width);

        // Снимок всей поверхности в 2× больше окна — координаты тоже в 2× больше.
        let r = glass::region_px(geom, 2.625, (1080, 2340), (2160, 4680));
        assert!((r.width - 341.0 * 2.625 * 2.0).abs() < 0.01, "ширина {}", r.width);
        assert!((r.y - 696.3 * 2.625 * 2.0).abs() < 0.06, "y {}", r.y);
    }

    /// Подписи капсулы: 12 pt по §10.3 и активная — плотнее (600 против 500).
    #[test]
    fn ui_dock_labels_typography() {
        let ui = include_str!("../ui/app.slint");
        assert!(ui.contains("font-size: 12px * root.s;"), "подпись 12 pt");
        assert!(ui.contains("font-weight: root.active ? 600 : 400;"), "вес подписи по документу");
        assert!(
            ui.contains("color: root.active ? #FFFFFF : rgba(255, 255, 255, 0.75);"),
            "цвет подписи: белый и 75% белого"
        );
    }

    #[test]
    fn ui_map_back_knows_all_task_screens() {
        let code = include_str!("lib.rs");
        assert!(
            code.contains("matches!(cur, 3 | 4 | 5 | 11)"),
            "возврат с карты должен вести в окно, откуда её открыли (3/4/5/11)"
        );
    }

    #[test]
    fn ui_map_returns_to_caller() {
        let ui = include_str!("../ui/app.slint");
        assert!(ui.contains("callback map_back();"), "нет возврата с карты");
        assert!(ui.contains("root.map_back()"), "на карте нет кнопки возврата");
        // Возврат ведёт туда, откуда открыли карту.
        let code = include_str!("lib.rs");
        assert!(code.contains("map_back_screen"), "карта не помнит, откуда её открыли");
    }
}

/// Стекло нижней панели рисует Skia (Требования R2/S1). Любая ошибка — не падение:
/// остаётся обычная заливка панели.
#[cfg(target_os = "android")]
fn install_glass(ui: &MainWindow) {
    refresh_dock_tiles(ui);
    // Растр под плотность экрана: иначе на 2x/3.5x стекло растягивается и мылится.
    let scale = ui.window().scale_factor();
    let dock = glass::Region {
        x: 0.0,
        y: 0.0,
        width: ui.get_dock_w() * scale,
        height: ui.get_dock_h() * scale,
    };
    let fitted = dock.width >= 8.0 && dock.height >= 8.0;
    let Ok((width, height, mut rgba)) = std::panic::catch_unwind(move || {
        if fitted {
            glass::dock_panel_for(dock)
        } else {
            glass::dock_panel()
        }
    }) else {
        println!("glass: Skia не отрисовал панель, остаётся обычная заливка");
        return;
    };
    if rgba.iter().all(|b| *b == 0) {
        println!("glass: пустой растр, остаётся обычная заливка");
        return;
    }
    println!("glass: капсула {width}x{height} на Skia, {} КБ", rgba.len() / 1024);
    let buffer =
        slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&rgba, width, height);
    ui.set_glass_nav(slint::Image::from_rgba8_premultiplied(buffer));
}

/// Область капсулы в пикселях кадра. Кадр и окно могут отличаться по размеру
/// (снимок всей поверхности против размера окна), поэтому пересчёт идёт через их
/// отношение, а не только через `scale_factor`.
/// Плитки капсулы: сквиркл-маска §11.2, стеклянная заливка, кромка и глиф рисуются
/// Skia сразу в пикселях экрана. Поэтому иконка одинаково чёткая на 2x…3.5x, край
/// не «мылится» растягиванием, а от GPU ничего не зависит — путь растра на CPU.
/// Минимальный шаг между пересборками дока при прокрутке: 120 мс ≈ 8 раз в секунду.
const DOCK_REFRESH_MS: u64 = 120;

/// Начало плитки дока в пикселях кадра: те же доли, что в `app.slint`.
fn dock_tile_origin(ui: &MainWindow, index: usize, scale: f32) -> (f32, f32) {
    let w = ui.get_dock_w() * scale;
    let tile = w * 0.1748;
    let pad = w * 0.0445;
    let gap = w * 0.0706;
    let x = ui.get_dock_left() * scale + pad + index as f32 * (tile + gap);
    let y = ui.get_dock_top() * scale + (ui.get_dock_h() * scale - tile) / 2.0;
    (x, y)
}

fn refresh_dock_tiles(ui: &MainWindow) {
    let scale = ui.window().scale_factor();
    let size_pt = ui.get_dock_tile_pt();
    if !(8.0..=200.0).contains(&size_pt) {
        return;
    }
    // Обе стороны кросс-фейда: обычная плитка и активная. Slint проявляет активную
    // по прозрачности, поэтому смена вкладки идёт плавно, без подмены картинки.
    let make = |glyph: glass::Glyph, tint: [u8; 3], active: bool, index: usize| {
        let (x0, y0) = dock_tile_origin(ui, index, scale);
        let (w, h, mut rgba) = glass::dock_tile(glass::Tile {
            origin: (x0, y0),
            size_pt,
            scale,
            glyph,
            tint,
            active,
        });
        let buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&rgba, w, h);
        slint::Image::from_rgba8_premultiplied(buffer)
    };
    ui.set_dock_tile0(make(glass::Glyph::Home, [0xF2, 0xC1, 0x4E], false, 0));
    ui.set_dock_tile1(make(glass::Glyph::Rolls, [0x30, 0xD1, 0x58], false, 1));
    ui.set_dock_tile2(make(glass::Glyph::Tasks, [0x0A, 0x84, 0xFF], false, 2));
    ui.set_dock_tile3(make(glass::Glyph::More, [0xBF, 0x5A, 0xF2], false, 3));
    ui.set_dock_tile0_on(make(glass::Glyph::Home, [0xF2, 0xC1, 0x4E], true, 0));
    ui.set_dock_tile1_on(make(glass::Glyph::Rolls, [0x30, 0xD1, 0x58], true, 1));
    ui.set_dock_tile2_on(make(glass::Glyph::Tasks, [0x0A, 0x84, 0xFF], true, 2));
    ui.set_dock_tile3_on(make(glass::Glyph::More, [0xBF, 0x5A, 0xF2], true, 3));
}

/// Материал капсулы по живому кадру экрана: Skia размывает то, что реально лежит
/// под стеклом, тонирует по яркости и добавляет кромки (S2, docs/IOS27_STYLE.md §23).
#[cfg(target_os = "android")]
fn refresh_dock_glass(ui: &slint::Weak<MainWindow>) {
    let Some(ui) = ui.upgrade() else { return };
    if !ui.get_nav_visible() {
        return; // капсулы нет — снимок не нужен
    }
    let window_px = ui.window().size();
    let scale = ui.window().scale_factor();
    let geom = (ui.get_dock_left(), ui.get_dock_top(), ui.get_dock_w(), ui.get_dock_h());
    ui.set_glass_probe(true);
    // Паникующий рендерер не должен ронять приложение: без снимка остаётся градиент.
    let frame = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ui.window().take_snapshot()
    }));
    ui.set_glass_probe(false);
    let Ok(Ok(frame)) = frame else { return };
    let pixels = frame.as_slice();
    // Rgba8Pixel — ровно четыре u8 подряд (r, g, b, a), поэтому кадр читается
    // как байты без копирования миллиона пикселей.
    let bytes = unsafe { std::slice::from_raw_parts(pixels.as_ptr().cast::<u8>(), pixels.len() * 4) };
    let frame_size = (frame.width(), frame.height());
    let region = glass::region_px(geom, scale, (window_px.width, window_px.height), frame_size);
    let Some((w, h, mut rgba)) =
        glass::dock_panel_from_screen(bytes, frame.width(), frame.height(), region)
    else {
        return;
    };
    let buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&rgba, w, h);
    ui.set_glass_nav(slint::Image::from_rgba8_premultiplied(buffer));
}

/// Обновление стекла с задержкой: прокрутка и перерисовки идут потоком, а снимок
/// экрана дорогой, поэтому события схлопываются в один кадр через 80 мс.
#[cfg(target_os = "android")]
fn schedule_dock_glass(ui: &slint::Weak<MainWindow>) {
    use std::time::Duration;
    thread_local! {
        static DOCK_TIMER: slint::Timer = slint::Timer::default();
    }
    let weak = ui.clone();
    DOCK_TIMER.with(|timer| {
        timer.start(slint::TimerMode::SingleShot, Duration::from_millis(120), move || {
            refresh_dock_glass(&weak)
        });
    });
}
