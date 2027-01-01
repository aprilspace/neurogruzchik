//! Ядро «Нейрогрузчика»: модели, схема территории, маршрутизация, SQLite-хранилище.
//! Не зависит от UI — используется Slint-приложением и тестируется отдельно.

pub mod barcode;
pub mod board;
pub mod label;
pub mod model;
pub mod route;
pub mod scan;
pub mod storage;
pub mod territory;
pub mod undo;

pub use board::{
    demo_rolls, validate_location, validate_location_for_import, Board, CollectedUndo,
    ContainerParamsUndo, EdgeDistanceUndo, RollOutside, TakeUndo,
};
pub use model::*;
pub use route::{build_route, Route, RouteStop, StopCell, WalkGraph};
pub use storage::Storage;
pub use territory::seed_territory;
pub use undo::{UndoStack, UndoStep};

/// Текущее время в секундах Unix.
pub fn now_ts() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
