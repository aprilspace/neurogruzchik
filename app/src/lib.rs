//! «Нейрогрузчик» — Android-приложение на Rust + Slint (без Kotlin/Java/JNI).
//! Контроллер: связывает UI (ui/app.slint) с ядром neurocore (SQLite, маршруты, задания).

slint::include_modules!();

use neurocore::model::*;
use neurocore::route::Route;
use neurocore::{Board, Storage};
use slint::{ModelRc, VecModel};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::rc::Rc;

struct AppState {
    board: Board,
    storage: Storage,
    selected: BTreeSet<String>,
    /// Текущий открытый рулон (карточка).
    detail_id: String,
    /// Черновик места в карточке рулона.
    draft_container_idx: usize,
    draft_section: u32,
    draft_level: u8,
    draft_storage: StorageKind,
    draft_note: String,
    /// Текущее открытое задание.
    task_id: String,
    /// Последний построенный маршрут (для экрана «Маршрут»).
    route: Option<Route>,
    /// Куда вернуться из маршрута (экран).
    route_back_screen: i32,
    search: String,
    /// Экран карты, из которого пришли в редактор расстояний.
    map_back_screen: i32,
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
            draft_container_idx: 0,
            draft_section: 1,
            draft_level: 1,
            draft_storage: StorageKind::Rack,
            draft_note: String::new(),
            task_id: String::new(),
            route: None,
            route_back_screen: 0,
            search: String::new(),
            map_back_screen: 6,
        }
    }

    fn persist(&mut self) {
        let _ = self.storage.save_board(&self.board);
    }
}

fn fmt_time(ts: i64) -> String {
    if ts <= 0 {
        return "—".to_string();
    }
    // Простое локальное время без внешних крейтов: UTC + московское смещение не знаем,
    // поэтому показываем дату/время в UTC с пометкой.
    let secs = ts;
    let days = secs / 86400;
    let rem = secs % 86400;
    let (h, m) = (rem / 3600, (rem % 3600) / 60);
    // Гражданская дата из дней с 1970-01-01 (алгоритм Говарда Хиннанта).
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

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

struct Controller {
    state: AppState,
    ui: Rc<MainWindow>,
}

impl Controller {
    fn new(ui: MainWindow, db_path: PathBuf) -> Rc<RefCell<Controller>> {
        let c = Rc::new(RefCell::new(Controller {
            state: AppState::new(db_path),
            ui: Rc::new(ui),
        }));
        Controller::wire(&c);
        c.borrow().refresh_all();
        c
    }

    fn toast(&self, msg: &str) {
        self.ui.set_status_line(msg.into());
    }

    /// Полностью обновляет все данные UI из состояния.
    fn refresh_all(&self) {
        let ui = &self.ui;
        let st = &self.state;
        let b = &st.board;

        // Главная.
        let active_tasks = b.active_tasks().len();
        let selected = st.selected.len();
        ui.set_home_summary(
            format!(
                "Рулонов: {}  •  Контейнеров: {}  •  Активных заданий: {}  •  Отмечено рулонов: {}",
                b.rolls.len(),
                b.territory.containers.len(),
                active_tasks,
                selected
            )
            .into(),
        );

        // Список рулонов (с поиском).
        let q = st.search.trim().to_lowercase();
        let rows: Vec<RollRow> = b
            .rolls
            .iter()
            .filter(|r| {
                q.is_empty()
                    || r.id.to_lowercase().contains(&q)
                    || r.name.to_lowercase().contains(&q)
                    || r.color.to_lowercase().contains(&q)
                    || r.batch.to_lowercase().contains(&q)
                    || r.location.container.to_lowercase().contains(&q)
                    || r.location.code().to_lowercase().contains(&q)
                    || r.notes.to_lowercase().contains(&q)
            })
            .map(|r| RollRow {
                id: r.id.clone().into(),
                title: format!("{} • {} — {} [{}]", r.id, r.name, r.location.compact(), r.status.label()).into(),
                selected: st.selected.contains(&r.id),
            })
            .collect();
        ui.set_rolls(ModelRc::new(VecModel::from(rows)));
        ui.set_rolls_info(
            format!(
                "Показано {} из {}. «＋» — отметить рулон для задания и маршрута.",
                b.rolls
                    .iter()
                    .filter(|r| {
                        q.is_empty()
                            || r.id.to_lowercase().contains(&q)
                            || r.name.to_lowercase().contains(&q)
                            || r.color.to_lowercase().contains(&q)
                            || r.batch.to_lowercase().contains(&q)
                            || r.location.container.to_lowercase().contains(&q)
                            || r.location.code().to_lowercase().contains(&q)
                            || r.notes.to_lowercase().contains(&q)
                    })
                    .count(),
                b.rolls.len()
            )
            .into(),
        );

        // Экран заданий.
        let mut trows: Vec<TextRow> = Vec::new();
        for t in &b.tasks {
            trows.push(TextRow {
                id: t.id.clone().into(),
                title: format!("{} — {}", t.id, t.title).into(),
                subtitle: format!(
                    "{}  •  собрано {} из {}  •  создано {}",
                    t.status.label(),
                    t.collected_count(),
                    t.items.len(),
                    fmt_time(t.created_at)
                )
                .into(),
            });
        }
        ui.set_tasks(ModelRc::new(VecModel::from(trows)));
        ui.set_tasks_info(
            "Задания используют отмеченные рулоны. Отметьте рулоны на экране «Рулоны» или создайте пустое задание."
                .into(),
        );

        // Карта и рёбра.
        self.refresh_map();

        // Настройки.
        let s = &b.territory.settings;
        ui.set_settings_speed(format!("{}", round1(s.walk_speed_m_per_min)).into());
        ui.set_settings_climb_penalty(format!("{}", round1(s.climb_penalty_m)).into());
        ui.set_settings_descent_penalty(format!("{}", round1(s.descent_penalty_m)).into());
        ui.set_settings_climb_seconds(format!("{}", round1(s.climb_seconds)).into());
        ui.set_settings_descent_seconds(format!("{}", round1(s.descent_seconds)).into());

        // Открытые детали — если есть.
        if !st.detail_id.is_empty() && st.task_id.is_empty() {
            self.refresh_detail();
        }
        if !st.task_id.is_empty() {
            self.refresh_task();
        }
        if st.route.is_some() {
            self.refresh_route();
        }
    }

    fn refresh_map(&self) {
        let ui = &self.ui;
        let t = &self.state.board.territory;
        // Масштабирование схемы в поле 360 x 380.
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
        let k = ((360.0 - 2.0 * pad) / spanx).min((380.0 - 2.0 * pad) / spany);
        let sx = |x: f64| -> f32 { (pad + (x - minx) * k) as f32 };
        let sy = |y: f64| -> f32 { (pad + (y - miny) * k) as f32 };

        let mut lines: Vec<MapLine> = Vec::new();
        for e in &t.edges {
            let (a, b) = match (t.nodes.iter().find(|n| n.id == e.a), t.nodes.iter().find(|n| n.id == e.b)) {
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
        // Здание склада.
        if let Some(w) = t.warehouse_node() {
            boxes.push(MapBox {
                mx: sx(w.x) - 18.0,
                my: sy(w.y) - 12.0,
                mw: 36.0,
                mh: 24.0,
                label: "Склад".into(),
                kind: 4,
                hi: false,
            });
        }
        // Контейнеры текущего маршрута подсвечиваются на схеме.
        let route_containers: std::collections::HashSet<String> = self
            .state
            .route
            .as_ref()
            .map(|r| r.stops.iter().map(|s| s.container_id.clone()).collect())
            .unwrap_or_default();
        // Узлы-развилки.
        let mut dots: Vec<MapDot> = Vec::new();
        for n in &t.nodes {
            match n.kind {
                NodeKind::Junction | NodeKind::Entrance => dots.push(MapDot {
                    mx: sx(n.x),
                    my: sy(n.y),
                    label: n.label.clone().into(),
                }),
                NodeKind::StairsBottom | NodeKind::StairsTop => dots.push(MapDot {
                    mx: sx(n.x),
                    my: sy(n.y),
                    label: n.label.clone().into(),
                }),
                _ => {}
            }
        }
        ui.set_map_dots(ModelRc::new(VecModel::from(dots)));

        for c in &t.containers {
            let kind = match c.kind {
                ContainerKind::Regular if c.level == 1 => 0,
                ContainerKind::Regular => 1,
                ContainerKind::Small => 2,
                ContainerKind::Detached => 3,
            };
            boxes.push(MapBox {
                mx: sx(c.x),
                my: sy(c.y),
                mw: (c.w * k) as f32,
                mh: (c.h * k) as f32,
                label: c.id.clone().into(),
                kind,
                hi: route_containers.contains(&c.id),
            });
        }
        ui.set_map_boxes(ModelRc::new(VecModel::from(boxes)));
        ui.set_map_note(
            format!(
                "{} {}",
                if t.approx { "СХЕМА ПРИМЕРНАЯ." } else { "" },
                t.note
            )
            .into(),
        );

        // Рёбра для редактора расстояний.
        let erows: Vec<EdgeRow> = t
            .edges
            .iter()
            .map(|e| {
                let la = t.nodes.iter().find(|n| n.id == e.a).map(|n| n.label.clone()).unwrap_or(e.a.clone());
                let lb = t.nodes.iter().find(|n| n.id == e.b).map(|n| n.label.clone()).unwrap_or(e.b.clone());
                EdgeRow {
                    id: e.id.clone().into(),
                    title: format!("{} — {} ({})", la, lb, if e.label.is_empty() { e.id.as_str() } else { e.label.as_str() }).into(),
                    distance: format!("{}", round1(e.distance_m)).into(),
                    closed: e.closed,
                }
            })
            .collect();
        self.ui.set_edges(ModelRc::new(VecModel::from(erows)));
    }

    fn refresh_detail(&self) {
        let ui = &self.ui;
        let st = &self.state;
        let r = match st.board.roll(&st.detail_id) {
            Some(r) => r.clone(),
            None => return,
        };
        ui.set_detail_id(r.id.clone().into());
        ui.set_detail_title(format!("{} — {}", r.id, r.name).into());
        ui.set_detail_name(r.name.clone().into());
        ui.set_detail_color(r.color.clone().into());
        ui.set_detail_batch(r.batch.clone().into());
        ui.set_detail_length(format!("{}", if r.length_m > 0.0 { r.length_m } else { 0.0 }).into());
        ui.set_detail_notes(r.notes.clone().into());
        ui.set_detail_status(format!("Статус: {}", r.status.label()).into());

        // Черновик места: текущие значения из рулона.
        let t = &st.board.territory;
        match t.container(&r.location.container) {
            Some(c) => {
                ui.set_detail_place(format!("{} ({})", c.name, c.kind.label()).into());
                ui.set_detail_storage(r.location.storage.label().into());
                ui.set_detail_section(
                    if c.kind.has_racks() {
                        format!("{} из {}", r.location.section.max(1), c.sections.max(1))
                    } else {
                        "—".to_string()
                    }
                    .into(),
                );
                ui.set_detail_level(
                    if c.kind.has_racks() {
                        format!("{} из 3", r.location.level.clamp(1, 3))
                    } else {
                        "—".to_string()
                    }
                    .into(),
                );
            }
            None => {
                ui.set_detail_place(format!("Контейнер «{}» не найден на схеме", r.location.container).into());
                ui.set_detail_storage(r.location.storage.label().into());
                ui.set_detail_section("—".into());
                ui.set_detail_level("—".into());
            }
        }
        ui.set_detail_note(r.location.note.clone().into());

        // История рулона (новые сверху, последние 30).
        let mut hrows: Vec<HistRow> = Vec::new();
        for h in st.board.history.iter().rev().filter(|h| h.roll_id == r.id).take(30) {
            let extra = match (&h.from, &h.to) {
                (Some(from), Some(to)) => format!(" : {} → {}", from.compact(), to.compact()),
                _ => String::new(),
            };
            hrows.push(HistRow {
                title: format!("{} — {}{}", fmt_time(h.at), h.action, extra).into(),
                subtitle: if h.comment.is_empty() { h.roll_label.clone() } else { h.comment.clone() }.into(),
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
                ui.set_task_items(ModelRc::new(VecModel::from(Vec::new())));
                return;
            }
        };
        ui.set_task_id(t.id.clone().into());
        ui.set_task_title(format!("{} — {}", t.id, t.title).into());
        let mut summary = format!(
            "Статус: {} • Собрано {} из {}",
            t.status.label(),
            t.collected_count(),
            t.items.len()
        );
        if let Some(f) = t.finished_at {
            summary.push_str(&format!(" • Завершено {}", fmt_time(f)));
        }
        // Короткая сводка маршрута по несобранным.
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
        let rows: Vec<TextRow> = t
            .items
            .iter()
            .map(|it| {
                let (label, place) = match st.board.roll(&it.roll_id) {
                    Some(r) => (format!("{} {}", r.id, r.name), r.location.compact()),
                    None => (it.roll_id.clone(), "нет в базе".to_string()),
                };
                TextRow {
                    id: it.roll_id.clone().into(),
                    title: format!("{} {} — {}", if it.collected { "✓ собран" } else { "☐ не собран" }, label, place).into(),
                    subtitle: "".into(),
                }
            })
            .collect();
        ui.set_task_items(ModelRc::new(VecModel::from(rows)));
    }

    fn refresh_route(&self) {
        let ui = &self.ui;
        let st = &self.state;
        let r = match &st.route {
            Some(r) => r,
            None => return,
        };
        let stops: Vec<StopRow> = r
            .stops
            .iter()
            .map(|s| {
                let mut sub = format!(
                    "{} • вход {} • к {} м, внутри {} м",
                    s.container_name, s.entrance_node, s.travel_m, s.inside_m
                );
                if s.inside_climbs > 0 {
                    sub.push_str(" • верхний уровень стеллажа");
                }
                if s.climbs > 0 || s.descents > 0 {
                    sub.push_str(&format!(" • лестница: ↑{} ↓{}", s.climbs, s.descents));
                }
                if !s.path_nodes.is_empty() {
                    sub.push_str(&format!(" • путь: {}", s.path_nodes.join(" → ")));
                }
                let cells = s
                    .cells
                    .iter()
                    .map(|c| {
                        format!(
                            "{}: {}",
                            c.code,
                            c.roll_ids.join(", ")
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("   |   ");
                StopRow {
                    order: format!("{}", s.order).into(),
                    title: format!("{} (рулонов: {})", s.container_id, s.roll_count).into(),
                    subtitle: sub.into(),
                    cells: cells.into(),
                }
            })
            .collect();
        ui.set_stops(ModelRc::new(VecModel::from(stops)));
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
            "Всего: {} шт • путь {:.0} м (по территории {:.0} м, внутри контейнеров {:.0} м) • ~{:.0} мин\nЛестницы: подъёмов {}, спусков {} • Рулонов: {} • Точек: {}\nОптимизация: {}\nВозврат к складу: {:.0} м (лестниц: ↑{} ↓{})",
            r.total_rolls,
            r.total_m,
            r.outside_m,
            r.inside_m,
            r.minutes,
            r.climbs,
            r.descents,
            r.total_rolls,
            r.stops.len(),
            r.order_optimized_by,
            r.return_m,
            r.return_climbs,
            r.return_descents
        );
        if !r.containers.is_empty() {
            summary.push_str(&format!("\nПорядок контейнеров: {}", r.containers.join(" → ")));
        }
        ui.set_route_summary(summary.into());
    }

    fn wire(c: &Rc<RefCell<Controller>>) {
        let ui = Controller::ui_of(c);

        // Навигация.
        {
            let cc = c.clone();
            ui.on_nav(move |screen| {
                let mut s = cc.borrow_mut();
                s.ui.set_screen(screen);
                if screen != 1 {
                    // ничего
                }
                if screen == 5 && s.state.route.is_none() {
                    // Маршрут откроется после построения.
                }
                if screen == 6 {
                    s.state.map_back_screen = 6;
                    s.refresh_map();
                }
            });
        }

        // Поиск.
        {
            let cc = c.clone();
            ui.on_search_changed(move |t| {
                let mut s = cc.borrow_mut();
                s.state.search = t.to_string();
                s.refresh_all();
            });
        }

        // Открыть рулон.
        {
            let cc = c.clone();
            ui.on_roll_open(move |id| {
                let mut s = cc.borrow_mut();
                s.state.detail_id = id.to_string();
                s.state.task_id.clear();
                s.sync_draft_from_roll();
                s.refresh_detail();
                s.ui.set_screen(2);
            });
        }

        // Выбор рулона.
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
                s.toast("Отметки рулонов сняты");
            });
        }

        // Новый рулон.
        {
            let cc = c.clone();
            ui.on_roll_new(move || {
                let mut s = cc.borrow_mut();
                let now = neurocore::now_ts();
                let first = s.state.board.territory.containers.first().map(|c| c.id.clone()).unwrap_or_default();
                let roll = Roll {
                    id: String::new(),
                    name: "Новый рулон".to_string(),
                    color: String::new(),
                    batch: String::new(),
                    length_m: 0.0,
                    location: Location { container: first, storage: StorageKind::Rack, section: 1, level: 1, note: String::new() },
                    notes: String::new(),
                    status: RollStatus::AtPlace,
                    created_at: 0,
                    updated_at: 0,
                };
                let id = s.state.board.add_roll(roll, now);
                s.state.persist();
                s.state.detail_id = id;
                s.state.task_id.clear();
                s.state.search.clear();
                s.ui.set_search_text("".into());
                s.sync_draft_from_roll();
                s.refresh_all();
                s.ui.set_screen(2);
                s.toast("Создан новый рулон — заполните поля и сохраните");
            });
        }

        // Удалить рулон.
        {
            let cc = c.clone();
            ui.on_roll_delete(move || {
                let mut s = cc.borrow_mut();
                let id = s.state.detail_id.clone();
                if id.is_empty() {
                    return;
                }
                let before = s.state.board.rolls.len();
                s.state.board.rolls.retain(|r| r.id != id);
                if s.state.board.rolls.len() < before {
                    // Убираем из заданий.
                    for t in s.state.board.tasks.iter_mut() {
                        t.items.retain(|i| i.roll_id != id);
                    }
                    s.state.selected.remove(&id);
                    s.state.detail_id.clear();
                    s.state.persist();
                    s.refresh_all();
                    s.ui.set_screen(1);
                    s.toast(&format!("Рулон {} удалён", id));
                }
            });
        }

        // Сохранить изменения карточки.
        {
            let cc = c.clone();
            ui.on_roll_save(move || {
                let mut s = cc.borrow_mut();
                if s.apply_card_fields() {
                    s.sync_draft_from_roll();
                    s.state.persist();
                    s.refresh_all();
                    s.refresh_detail();
                    s.toast("Изменения сохранены");
                }
            });
        }

        // Перемещение рулона в черновик места.
        {
            let cc = c.clone();
            ui.on_roll_move(move || {
                let mut s = cc.borrow_mut();
                let id = s.state.detail_id.clone();
                s.apply_card_fields();
                s.state.draft_note = s.ui.get_detail_note().to_string();
                let loc = s.draft_location();
                match s.state.board.move_roll(&id, loc, "из карточки рулона", neurocore::now_ts()) {
                    Ok(()) => {
                        s.sync_draft_from_roll();
                        s.state.persist();
                        s.refresh_all();
                        s.refresh_detail();
                        s.toast("Рулон перемещён");
                    }
                    Err(e) => s.toast(&format!("Ошибка: {}", e)),
                }
            });
        }

        // Переключение статуса.
        {
            let cc = c.clone();
            ui.on_roll_set_status(move |idx| {
                let mut s = cc.borrow_mut();
                let id = s.state.detail_id.clone();
                let status = RollStatus::from_index(idx as i64);
                let fields_ok = s.apply_card_fields();
                if s.state.board.change_status(&id, status, "из карточки рулона", neurocore::now_ts()) {
                    s.state.persist();
                    s.refresh_all();
                    s.refresh_detail();
                    s.toast(&format!("Статус: {}", status.label()));
                } else if fields_ok {
                    s.state.persist();
                    s.refresh_all();
                    s.refresh_detail();
                    s.toast("Статус уже установлен");
                } else {
                    s.toast("Статус не изменён");
                }
            });
        }

        // Кнопки черновика места: контейнер.
        {
            let cc = c.clone();
            ui.on_detail_cont_step(move |dir| {
                let mut s = cc.borrow_mut();
                let n = s.state.board.territory.containers.len();
                if n == 0 {
                    return;
                }
                s.state.draft_note = s.ui.get_detail_note().to_string();
                // Берём контейнер из черновика (по индексу).
                let cur = s.state.draft_container_idx.min(n - 1);
                let next = if dir >= 0 { (cur + 1) % n } else { (cur + n - 1) % n };
                let c = s.state.board.territory.containers[next].clone();
                s.state.draft_container_idx = next;
                s.state.draft_storage = if c.kind == ContainerKind::Small { StorageKind::Pile } else { StorageKind::Rack };
                s.state.draft_section = if c.kind.has_racks() { s.state.draft_section.clamp(1, c.sections.max(1)) } else { 0 };
                s.state.draft_level = if c.kind.has_racks() { s.state.draft_level.clamp(1, 3) } else { 0 };
                s.show_draft();
            });
        }

        // Кнопка: секция.
        {
            let cc = c.clone();
            ui.on_detail_section_step(move |dir| {
                let mut s = cc.borrow_mut();
                let n = s.state.board.territory.containers.len();
                if n == 0 {
                    return;
                }
                s.state.draft_note = s.ui.get_detail_note().to_string();
                let c = s.state.board.territory.containers[s.state.draft_container_idx.min(n - 1)].clone();
                if !c.kind.has_racks() {
                    s.toast("В маленьком контейнере секций нет — общая куча");
                    return;
                }
                let maxs = c.sections.max(1);
                let cur = s.state.draft_section.max(1).min(maxs) as i32;
                let mut next = cur + if dir >= 0 { 1 } else { -1 };
                if next < 1 {
                    next = maxs as i32;
                }
                if next as u32 > maxs {
                    next = 1;
                }
                s.state.draft_section = next as u32;
                s.show_draft();
            });
        }

        // Кнопка: уровень.
        {
            let cc = c.clone();
            ui.on_detail_level_step(move |dir| {
                let mut s = cc.borrow_mut();
                let n = s.state.board.territory.containers.len();
                if n == 0 {
                    return;
                }
                s.state.draft_note = s.ui.get_detail_note().to_string();
                let c = s.state.board.territory.containers[s.state.draft_container_idx.min(n - 1)].clone();
                if !c.kind.has_racks() {
                    s.toast("В маленьком контейнере уровней нет — общая куча");
                    return;
                }
                let cur = s.state.draft_level.clamp(1, 3) as i32;
                let mut next = cur + if dir >= 0 { 1 } else { -1 };
                if next < 1 {
                    next = 3;
                }
                if next > 3 {
                    next = 1;
                }
                s.state.draft_level = next as u8;
                s.show_draft();
            });
        }

        // Кнопка: тип хранения.
        {
            let cc = c.clone();
            ui.on_detail_storage_toggle(move || {
                let mut s = cc.borrow_mut();
                let n = s.state.board.territory.containers.len();
                if n == 0 {
                    return;
                }
                s.state.draft_note = s.ui.get_detail_note().to_string();
                let c = s.state.board.territory.containers[s.state.draft_container_idx.min(n - 1)].clone();
                if !c.kind.has_racks() {
                    s.state.draft_storage = StorageKind::Pile;
                    s.toast("Маленький контейнер: только общая куча");
                } else {
                    s.state.draft_storage = StorageKind::Rack;
                    s.toast("Обычный/отдельный контейнер: только стеллаж");
                }
                s.show_draft();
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
                    t.title = if title.trim().is_empty() { format!("Задание {}", id) } else { title.trim().to_string() };
                }
                s.state.task_id = id.clone();
                s.state.selected.clear();
                s.ui.set_new_task_title("".into());
                s.state.persist();
                s.refresh_all();
                s.refresh_task();
                s.ui.set_screen(4);
                s.toast(&format!("Создано задание {} (рулонов: {})", id, ids.len()));
            });
        }

        // Задание: добавить отмеченные в открытое.
        {
            let cc = c.clone();
            ui.on_task_add_selected(move || {
                let mut s = cc.borrow_mut();
                let tid = s.state.task_id.clone();
                if tid.is_empty() {
                    s.toast("Сначала откройте задание, затем добавляйте рулоны");
                    return;
                }
                if s.state.board.task(&tid).map(|t| t.status == TaskStatus::Done).unwrap_or(false) {
                    s.toast("Задание завершено — сначала откройте его снова");
                    return;
                }
                let ids: Vec<String> = s.state.selected.iter().cloned().collect();
                if ids.is_empty() {
                    s.toast("Сначала отметьте рулоны на экране «Рулоны»");
                    return;
                }
                let added = s.state.board.add_items_to_task(&tid, &ids);
                if added > 0 {
                    s.state.selected.clear();
                    s.state.persist();
                    s.refresh_all();
                    s.refresh_task();
                    s.toast(&format!("Добавлено рулонов: {}", added));
                } else {
                    s.toast("Отмеченные рулоны уже есть в задании");
                }
            });
        }

        // Задание: открыть.
        {
            let cc = c.clone();
            ui.on_task_open(move |id| {
                let mut s = cc.borrow_mut();
                s.state.task_id = id.to_string();
                s.state.detail_id.clear();
                s.refresh_task();
                s.ui.set_screen(4);
            });
        }

        // Задание: завершить.
        {
            let cc = c.clone();
            ui.on_task_finish(move |id| {
                let mut s = cc.borrow_mut();
                let id = if id.is_empty() { s.state.task_id.clone() } else { id.to_string() };
                if s.state.board.finish_task(&id, neurocore::now_ts()) {
                    s.state.persist();
                    s.refresh_all();
                    s.refresh_task();
                    s.toast("Задание завершено: собранные рулоны отмечены «выдан»");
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

        // Задание: убрать рулон из задания.
        {
            let cc = c.clone();
            ui.on_task_item_remove(move |roll_id| {
                let mut s = cc.borrow_mut();
                let tid = s.state.task_id.clone();
                let rid = roll_id.to_string();
                if s.state.board.task(&tid).map(|t| t.status == TaskStatus::Done).unwrap_or(false) {
                    s.toast("Задание завершено — сначала откройте его снова");
                    return;
                }
                if s.state.board.remove_item_from_task(&tid, &rid) {
                    s.state.persist();
                    s.refresh_all();
                    s.refresh_task();
                    s.toast(&format!("Рулон {} убран из задания", rid));
                }
            });
        }

        // Задание: переключить «собран».
        {
            let cc = c.clone();
            ui.on_task_item_toggle(move |roll_id| {
                let mut s = cc.borrow_mut();
                let tid = s.state.task_id.clone();
                let rid = roll_id.to_string();
                if s.state.board.task(&tid).map(|t| t.status == TaskStatus::Done).unwrap_or(false) {
                    s.toast("Задание завершено — сначала откройте его снова");
                    return;
                }
                let cur = s
                    .state
                    .board
                    .task(&tid)
                    .and_then(|t| t.items.iter().find(|i| i.roll_id == rid).map(|i| i.collected))
                    .unwrap_or(false);
                if s.state.board.mark_collected(&tid, &rid, !cur, neurocore::now_ts()) {
                    s.state.persist();
                    s.refresh_all();
                    s.refresh_task();
                }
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
                        s.state.route_back_screen = 4;
                        s.ui.set_route_title(format!("Маршрут по заданию {}", tid).into());
                        s.refresh_route();
                        s.refresh_map();
                        s.ui.set_screen(5);
                    }
                    None => s.toast("Задание не найдено"),
                }
            });
        }

        // Маршрут по отмеченным рулонам.
        {
            let cc = c.clone();
            ui.on_route_build_selected(move || {
                let mut s = cc.borrow_mut();
                let ids: Vec<String> = s.state.selected.iter().cloned().collect();
                let r = s.state.board.route_for_rolls(&ids);
                s.ui.set_route_title(
                    if ids.is_empty() {
                        "Маршрут (рулоны не отмечены)".to_string()
                    } else {
                        format!("Маршрут по отмеченным рулонам ({})", ids.len())
                    }
                    .into(),
                );
                s.state.route = Some(r);
                s.state.route_back_screen = 0;
                s.refresh_route();
                s.refresh_map();
                s.ui.set_screen(5);
            });
        }

        // Маршрут: назад.
        {
            let cc = c.clone();
            ui.on_route_back(move || {
                let s = cc.borrow();
                let back = s.state.route_back_screen;
                s.ui.set_screen(back);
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
                s.refresh_map();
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
                s.refresh_map();
            });
        }

        // Настройки: сохранить.
        {
            let cc = c.clone();
            ui.on_settings_save(move || {
                let mut s = cc.borrow_mut();
                let parse = |t: String, def: f64, lo: f64, hi: f64| -> f64 {
                    t.trim().replace(',', ".").parse::<f64>().ok().filter(|v| v.is_finite()).map(|v| v.clamp(lo, hi)).unwrap_or(def)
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
                s.refresh_all();
                s.toast("Настройки сохранены");
            });
        }

        // Экспорт JSON.
        {
            let cc = c.clone();
            ui.on_export_json(move || {
                let s = cc.borrow_mut();
                let json = s.state.board.export_json();
                s.ui.set_export_text(json.into());
                s.ui.set_export_visible(true);
                s.toast("JSON выгружен в поле ниже — можно скопировать");
            });
        }

        // Импорт JSON.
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
                        s.state.persist();
                        s.refresh_all();
                        s.toast("Данные импортированы");
                    }
                    Err(e) => s.toast(&format!("Импорт не удался: {}", e)),
                }
            });
        }

        // Сброс демо.
        {
            let cc = c.clone();
            ui.on_reset_demo(move || {
                let mut s = cc.borrow_mut();
                let now = neurocore::now_ts();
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
                s.state.search.clear();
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

    fn draft_location(&self) -> Location {
        let st = &self.state;
        let n = st.board.territory.containers.len();
        let c = if n == 0 { None } else { Some(&st.board.territory.containers[st.draft_container_idx.min(n - 1)]) };
        match c {
            Some(c) => {
                if c.kind == ContainerKind::Small {
                    Location {
                        container: c.id.clone(),
                        storage: StorageKind::Pile,
                        section: 0,
                        level: 0,
                        note: self.state.draft_note.trim().to_string(),
                    }
                } else {
                    Location {
                        container: c.id.clone(),
                        storage: StorageKind::Rack,
                        section: self.state.draft_section.max(1),
                        level: self.state.draft_level.clamp(1, 3),
                        note: String::new(),
                    }
                }
            }
            None => Location::default(),
        }
    }

    /// Синхронизирует черновик места с открытым рулоном.
    fn sync_draft_from_roll(&mut self) {
        let id = self.state.detail_id.clone();
        let roll = match self.state.board.roll(&id) {
            Some(r) => r.clone(),
            None => return,
        };
        let t = &self.state.board.territory;
        match t.containers.iter().position(|c| c.id == roll.location.container) {
            Some(cidx) => {
                let c = &t.containers[cidx];
                self.state.draft_container_idx = cidx;
                self.state.draft_storage = if c.kind == ContainerKind::Small { StorageKind::Pile } else { StorageKind::Rack };
                self.state.draft_section = if c.kind.has_racks() { roll.location.section.max(1) } else { 0 };
                self.state.draft_level = if c.kind.has_racks() { roll.location.level.clamp(1, 3) } else { 0 };
                self.state.draft_note = roll.location.note.clone();
            }
            None => {
                self.state.draft_container_idx = 0;
                self.state.draft_storage = roll.location.storage;
                self.state.draft_section = roll.location.section.max(1);
                self.state.draft_level = roll.location.level.clamp(1, 3);
                self.state.draft_note = roll.location.note.clone();
            }
        }
    }

    /// Переносит введённые в карточке поля в модель рулона (без записи в БД).
    fn apply_card_fields(&mut self) -> bool {
        let id = self.state.detail_id.clone();
        let name = self.ui.get_detail_name().to_string();
        let color = self.ui.get_detail_color().to_string();
        let batch = self.ui.get_detail_batch().to_string();
        let length: f64 = self.ui.get_detail_length().to_string().trim().replace(',', ".").parse().unwrap_or(0.0);
        let notes = self.ui.get_detail_notes().to_string();
        let now = neurocore::now_ts();
        if let Some(r) = self.state.board.roll_mut(&id) {
            r.name = if name.trim().is_empty() { "Без названия".to_string() } else { name.trim().to_string() };
            r.color = color.trim().to_string();
            r.batch = batch.trim().to_string();
            r.length_m = if length.is_finite() && length > 0.0 { length } else { 0.0 };
            r.notes = notes.trim().to_string();
            r.updated_at = now;
            true
        } else {
            false
        }
    }

    /// Отображает черновик места в UI карточки.
    fn show_draft(&self) {
        let ui = &self.ui;
        let st = &self.state;
        let n = st.board.territory.containers.len();
        if n == 0 {
            return;
        }
        let c = &st.board.territory.containers[st.draft_container_idx.min(n - 1)];
        ui.set_detail_place(format!("{} ({})", c.name, c.kind.label()).into());
        if c.kind == ContainerKind::Small {
            ui.set_detail_storage(StorageKind::Pile.label().into());
            ui.set_detail_section("—".into());
            ui.set_detail_level("—".into());
        } else {
            ui.set_detail_storage(StorageKind::Rack.label().into());
            ui.set_detail_section(format!("{} из {}", st.draft_section.max(1), c.sections.max(1)).into());
            ui.set_detail_level(format!("{} из 3", st.draft_level.clamp(1, 3)).into());
        }
        ui.set_detail_note(st.draft_note.clone().into());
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
    slint::android::init(app).unwrap();
    run_app(db_path);
}

/// Запуск UI. На не-Android сборке позволяет запускать настольную версию.
pub fn run_app(db_path: PathBuf) {
    let ui = MainWindow::new().expect("MainWindow");
    let controller = Controller::new(ui, db_path);
    let handle = controller.borrow().ui.clone();
    handle.run().expect("slint event loop");
    drop(controller);
}
