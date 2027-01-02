//! Модели данных «Нейрогрузчика»: ролики, задания, история, территория склада.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum RollStatus {
    AtPlace,
    Reserved,
    Picking,
    Issued,
    Moved,
}

impl RollStatus {
    pub fn label(self) -> &'static str {
        match self {
            RollStatus::AtPlace => "на месте",
            RollStatus::Reserved => "зарезервирован",
            RollStatus::Picking => "собирается",
            RollStatus::Issued => "выдан",
            RollStatus::Moved => "перемещён",
        }
    }

    pub fn index(self) -> i64 {
        match self {
            RollStatus::AtPlace => 0,
            RollStatus::Reserved => 1,
            RollStatus::Picking => 2,
            RollStatus::Issued => 3,
            RollStatus::Moved => 4,
        }
    }

    pub fn from_index(i: i64) -> RollStatus {
        match i {
            1 => RollStatus::Reserved,
            2 => RollStatus::Picking,
            3 => RollStatus::Issued,
            4 => RollStatus::Moved,
            _ => RollStatus::AtPlace,
        }
    }

    pub const ALL: [RollStatus; 5] = [
        RollStatus::AtPlace,
        RollStatus::Reserved,
        RollStatus::Picking,
        RollStatus::Issued,
        RollStatus::Moved,
    ];
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum StorageKind {
    Rack,
    Pile,
}

impl StorageKind {
    pub fn label(self) -> &'static str {
        match self {
            StorageKind::Rack => "стеллаж",
            StorageKind::Pile => "общая куча",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default, Hash)]
pub struct Location {
    pub container: String,
    #[serde(default)]
    pub storage: StorageKind,
    /// Номер секции (1..=sections) для стеллажа; 0 для кучи.
    #[serde(default)]
    pub section: u32,
    /// Уровень 1 = нижний, 2 = средний, 3 = верхний; 0 для кучи.
    #[serde(default)]
    pub level: u8,
    /// Приблизительное положение в куче (для маленького контейнера).
    #[serde(default)]
    pub note: String,
}

impl Default for StorageKind {
    fn default() -> Self {
        StorageKind::Rack
    }
}

impl Location {
    pub fn code(&self) -> String {
        match self.storage {
            StorageKind::Rack => format!(
                "{} / С{:02} / У{:02}",
                self.container, self.section, self.level
            ),
            StorageKind::Pile => {
                let n = self.note.trim();
                if n.is_empty() {
                    format!("{} / Общая куча", self.container)
                } else {
                    format!("{} / Общая куча ({})", self.container, n)
                }
            }
        }
    }

    pub fn compact(&self) -> String {
        match self.storage {
            StorageKind::Rack => format!("{}/С{:02}/У{:02}", self.container, self.section, self.level),
            StorageKind::Pile => format!("{}/куча", self.container),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ContainerKind {
    Regular,
    Small,
    Detached,
}

impl ContainerKind {
    pub fn label(self) -> &'static str {
        match self {
            ContainerKind::Regular => "обычный контейнер",
            ContainerKind::Small => "маленький контейнер",
            ContainerKind::Detached => "отдельный контейнер",
        }
    }

    pub fn has_racks(self) -> bool {
        !matches!(self, ContainerKind::Small)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Container {
    pub id: String,
    pub name: String,
    pub kind: ContainerKind,
    /// 1 = нижний уровень (на земле), 2 = верхний уровень (только через лестницу).
    #[serde(default = "default_level")]
    pub level: u8,
    pub entrance_node: String,
    /// Число отсеков (секций) вдоль контейнера; общее для всего контейнера.
    #[serde(default)]
    pub sections: u32,
    /// Число полок по высоте (1 — только нижняя); общее для всего контейнера.
    #[serde(default = "default_shelves")]
    pub shelves: u32,
    #[serde(default = "default_first_section")]
    pub first_section_m: f64,
    #[serde(default = "default_section_step")]
    pub section_step_m: f64,
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
    #[serde(default)]
    pub w: f64,
    #[serde(default)]
    pub h: f64,
    #[serde(default)]
    pub note: String,
}

fn default_level() -> u8 {
    1
}
fn default_shelves() -> u32 {
    3
}

/// Пределы, которые понимает схема: больше не влезает на экран телефона.
pub const MAX_BAYS: u32 = 99;
pub const MAX_SHELVES: u32 = 9;
fn default_first_section() -> f64 {
    1.0
}
fn default_section_step() -> f64 {
    1.5
}

impl Container {
    pub fn bays(&self) -> u32 {
        self.sections.max(1)
    }

    pub fn shelf_count(&self) -> u32 {
        self.shelves.clamp(1, MAX_SHELVES)
    }

    pub fn section_depth_m(&self, section: u32) -> f64 {
        if !self.kind.has_racks() || section == 0 {
            return 0.0;
        }
        self.first_section_m + (section.saturating_sub(1)) as f64 * self.section_step_m
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    Warehouse,
    Entrance,
    StairsBottom,
    StairsTop,
    Junction,
}

impl NodeKind {
    pub fn is_entrance(self) -> bool {
        matches!(self, NodeKind::Entrance)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MapNode {
    pub id: String,
    pub label: String,
    pub kind: NodeKind,
    pub x: f64,
    pub y: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MapEdge {
    pub id: String,
    pub a: String,
    pub b: String,
    pub distance_m: f64,
    #[serde(default)]
    pub closed: bool,
    #[serde(default)]
    pub label: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Settings {
    /// Скорость пешего шага с грузом, м/мин.
    #[serde(default = "default_speed")]
    pub walk_speed_m_per_min: f64,
    /// Условная стоимость подъёма по лестнице в метрах маршрутного критерия.
    #[serde(default = "default_climb_penalty")]
    pub climb_penalty_m: f64,
    /// Условная стоимость спуска.
    #[serde(default = "default_descent_penalty")]
    pub descent_penalty_m: f64,
    #[serde(default = "default_climb_seconds")]
    pub climb_seconds: f64,
    #[serde(default = "default_descent_seconds")]
    pub descent_seconds: f64,
    /// Автообучение на подтверждённых полях (PLAN A15–A17).
    #[serde(default = "default_autotrain")]
    pub autotrain: bool,
    /// Лимит данных дообучения, МБ. Старые записи вытесняются, лимит не превышается.
    #[serde(default = "default_autotrain_limit_mb")]
    pub autotrain_limit_mb: f64,
    /// Подписи под иконками капсулы нижней навигации.
    #[serde(default = "default_nav_labels")]
    pub nav_labels: bool,
    /// Плавные анимации интерфейса: переходы экранов, появление капсулы, кросс-фейд
    /// иконок дока. Выключено — интерфейс переключается мгновенно (для слабого железа).
    #[serde(default = "default_smooth")]
    pub smooth: bool,
}

fn default_smooth() -> bool {
    // Включено: без анимаций смена экрана выглядит рывком (§23.11).
    true
}

fn default_nav_labels() -> bool {
    // «Выкл» — как у эталона: в доке iOS подписей нет, и только без них плитка
    // получает полные 0.666 высоты капсулы. Настройка «Ещё» включает подписи.
    false
}

fn default_autotrain() -> bool {
    true
}

fn default_autotrain_limit_mb() -> f64 {
    150.0
}

fn default_speed() -> f64 {
    60.0
}
fn default_climb_penalty() -> f64 {
    12.0
}
fn default_descent_penalty() -> f64 {
    3.0
}
fn default_climb_seconds() -> f64 {
    30.0
}
fn default_descent_seconds() -> f64 {
    12.0
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            walk_speed_m_per_min: default_speed(),
            climb_penalty_m: default_climb_penalty(),
            descent_penalty_m: default_descent_penalty(),
            climb_seconds: default_climb_seconds(),
            descent_seconds: default_descent_seconds(),
            autotrain: default_autotrain(),
            autotrain_limit_mb: default_autotrain_limit_mb(),
            nav_labels: default_nav_labels(),
            smooth: default_smooth(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Territory {
    pub nodes: Vec<MapNode>,
    pub edges: Vec<MapEdge>,
    pub containers: Vec<Container>,
    pub settings: Settings,
    /// true — схема примерная, масштаб условный.
    #[serde(default)]
    pub approx: bool,
    #[serde(default)]
    pub note: String,
    /// Версия стандартной схемы, по которой создана/мигрирована территория.
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
}

fn default_schema_version() -> u32 {
    1
}

impl Territory {
    pub fn container(&self, id: &str) -> Option<&Container> {
        self.containers.iter().find(|c| c.id == id)
    }
    pub fn container_mut(&mut self, id: &str) -> Option<&mut Container> {
        self.containers.iter_mut().find(|c| c.id == id)
    }
    /// Перемещает контейнер на схеме (координаты в логических единицах схемы).
    /// Точка входа контейнера едет вместе с ним — маршрут остаётся привязанным
    /// к контейнеру, а не к старым координатам узла.
    /// Возвращает true, если позиция реально изменилась.
    pub fn set_container_position(&mut self, id: &str, x: f64, y: f64) -> bool {
        if !x.is_finite() || !y.is_finite() {
            return false;
        }
        let nx = (x.clamp(-1000.0, 1000.0) * 10.0).round() / 10.0;
        let ny = (y.clamp(-1000.0, 1000.0) * 10.0).round() / 10.0;
        let moved = match self.container_mut(id) {
            Some(c) if c.x != nx || c.y != ny => {
                c.x = nx;
                c.y = ny;
                true
            }
            _ => false,
        };
        if moved {
            self.sync_entrance(id);
        }
        moved
    }
    /// Отображаемое имя контейнера (например, «1-й», «Микро-Чашкин»); если не найден — сам id.
    pub fn container_name(&self, id: &str) -> String {
        self.container(id)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| id.to_string())
    }
    pub fn warehouse_node(&self) -> Option<&MapNode> {
        self.nodes.iter().find(|n| n.kind == NodeKind::Warehouse)
    }
    pub fn warehouse_id(&self) -> String {
        self.warehouse_node()
            .map(|n| n.id.clone())
            .unwrap_or_else(|| "W".to_string())
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Roll {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub batch: String,
    #[serde(default)]
    pub length_m: f64,
    /// Вес ролика в килограммах; 0 — не указан.
    #[serde(default)]
    pub weight_kg: f64,
    pub location: Location,
    #[serde(default)]
    pub notes: String,
    pub status: RollStatus,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub updated_at: i64,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Active,
    Done,
}

impl TaskStatus {
    pub fn label(self) -> &'static str {
        match self {
            TaskStatus::Active => "активно",
            TaskStatus::Done => "завершено",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Hash)]
pub struct TaskItem {
    pub roll_id: String,
    #[serde(default)]
    pub collected: bool,
    #[serde(default)]
    pub collected_at: Option<i64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Hash)]
pub struct Task {
    pub id: String,
    pub title: String,
    pub created_at: i64,
    pub status: TaskStatus,
    #[serde(default)]
    pub finished_at: Option<i64>,
    #[serde(default)]
    pub items: Vec<TaskItem>,
}

impl Task {
    pub fn collected_count(&self) -> usize {
        self.items.iter().filter(|i| i.collected).count()
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Hash)]
pub struct HistoryEntry {
    pub id: String,
    pub roll_id: String,
    pub roll_label: String,
    pub at: i64,
    #[serde(default)]
    pub from: Option<Location>,
    #[serde(default)]
    pub to: Option<Location>,
    pub action: String,
    #[serde(default)]
    pub comment: String,
}

impl std::hash::Hash for Roll {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.id.hash(state);
        self.name.hash(state);
        self.color.hash(state);
        self.batch.hash(state);
        self.length_m.to_bits().hash(state);
        self.location.hash(state);
        self.notes.hash(state);
        self.status.hash(state);
        self.created_at.hash(state);
        self.updated_at.hash(state);
    }
}

#[cfg(test)]
mod tests {
    /// Плавные анимации включены по умолчанию, а старый файл склада без поля
    /// `smooth` читается как включённый: настройка не должна ломать загрузку.
    #[test]
    fn плавность_анимаций_включена_по_умолчанию() {
        let s = super::Settings::default();
        assert!(s.smooth);
        let old = r#"{"walk_speed_m_per_min": 60.0}"#;
        let parsed: super::Settings = serde_json::from_str(old).expect("старый файл склада");
        assert!(parsed.smooth, "без поля smooth анимации остаются включёнными");
        let mut off = super::Settings::default();
        off.smooth = false;
        let json = serde_json::to_string(&off).expect("сериализация");
        let back: super::Settings = serde_json::from_str(&json).expect("чтение");
        assert!(!back.smooth, "выключенная настройка не сохраняется");
    }

    #[test]
    fn move_container_position_rounds_and_rejects_invalid() {
        let mut t = crate::territory::seed_territory();
        let c = t.container("К01").unwrap().clone();
        assert!(t.set_container_position("К01", 55.26, 99.94));
        let moved = t.container("К01").unwrap();
        assert!((moved.x - 55.3).abs() < 1e-9);
        assert!((moved.y - 99.9).abs() < 1e-9);
        assert!(!t.set_container_position("К01", 55.3, 99.9));
        assert!(!t.set_container_position("К01", f64::NAN, 10.0));
        assert!(!t.set_container_position("нет-такого", 1.0, 2.0));
        // Отмена перемещения возвращает исходную позицию.
        assert!(t.set_container_position("К01", c.x, c.y));
        assert_eq!(t.container("К01").unwrap().x, c.x);
    }

    #[test]
    fn move_container_clamps_extreme_coordinates() {
        let mut t = crate::territory::seed_territory();
        assert!(t.set_container_position("К10", 99999.0, -99999.0));
        let c = t.container("К10").unwrap();
        assert_eq!(c.x, 1000.0);
        assert_eq!(c.y, -1000.0);
    }
}
