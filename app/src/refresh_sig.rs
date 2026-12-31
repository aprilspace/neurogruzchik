//! Отпечатки данных для пропуска перестроения моделей (этап A: A20, A23, A4).
//!
//! Перестроение списка роликов — это `String` на каждую строку: при 5 тыс. роликов
//! около 1,5 МБ аллокаций и 1–2 мс на каждое действие, даже если список не изменился.
//! Отпечаток считается одним проходом по данным без аллокаций (десятки микросекунд)
//! и позволяет не перестраивать модель, когда входные данные те же.
//!
//! Числа и обоснование — `docs/CONTEXT.md` §0.23.

use std::collections::hash_map::DefaultHasher;
use std::collections::BTreeSet;
use std::hash::{Hash, Hasher};

use neurocore::model::{Roll, Task, Territory};

fn finish(f: impl FnOnce(&mut DefaultHasher)) -> u64 {
    let mut h = DefaultHasher::new();
    f(&mut h);
    h.finish()
}

fn f64_bits(h: &mut DefaultHasher, v: f64) {
    v.to_bits().hash(h);
}

/// Всё, от чего зависят подписи места, схема карты и расстояния.
pub fn territory_sig(t: &Territory) -> u64 {
    finish(|h| {
        t.containers.len().hash(h);
        for c in &t.containers {
            c.id.hash(h);
            c.name.hash(h);
            (c.kind as u8).hash(h);
            c.level.hash(h);
            c.entrance_node.hash(h);
            c.sections.hash(h);
            c.shelves.hash(h);
            f64_bits(h, c.first_section_m);
            f64_bits(h, c.section_step_m);
            f64_bits(h, c.x);
            f64_bits(h, c.y);
            f64_bits(h, c.w);
            f64_bits(h, c.h);
            c.note.hash(h);
        }
        t.nodes.len().hash(h);
        for n in &t.nodes {
            n.id.hash(h);
            n.label.hash(h);
            (n.kind as u8).hash(h);
            f64_bits(h, n.x);
            f64_bits(h, n.y);
        }
        t.edges.len().hash(h);
        for e in &t.edges {
            e.id.hash(h);
            e.a.hash(h);
            e.b.hash(h);
            f64_bits(h, e.distance_m);
            e.closed.hash(h);
            e.label.hash(h);
        }
        f64_bits(h, t.settings.walk_speed_m_per_min);
        f64_bits(h, t.settings.climb_penalty_m);
        f64_bits(h, t.settings.descent_penalty_m);
        f64_bits(h, t.settings.climb_seconds);
        f64_bits(h, t.settings.descent_seconds);
        t.approx.hash(h);
        t.note.hash(h);
        t.schema_version.hash(h);
    })
}

/// Всё, от чего зависит список роликов: фильтр поиска, отметки и сами ролики.
/// `tsig` — отпечаток территории: подпись места берётся из схемы.
pub fn rolls_sig(rolls: &[Roll], selected: &BTreeSet<String>, query: &str, tsig: u64) -> u64 {
    finish(|h| {
        query.hash(h);
        tsig.hash(h);
        selected.len().hash(h);
        for id in selected {
            id.hash(h);
        }
        rolls.len().hash(h);
        for r in rolls {
            r.id.hash(h);
            r.name.hash(h);
            r.color.hash(h);
            r.batch.hash(h);
            r.notes.hash(h);
            r.location.container.hash(h);
            (r.location.storage as u8).hash(h);
            r.location.section.hash(h);
            r.location.level.hash(h);
            r.location.note.hash(h);
            (r.status as u8).hash(h);
        }
    })
}

/// Всё, от чего зависит список заданий.
pub fn tasks_sig(tasks: &[Task], tsig: u64, query: &str, only_incomplete: bool) -> u64 {
    finish(|h| {
        tsig.hash(h);
        query.hash(h);
        only_incomplete.hash(h);
        tasks.len().hash(h);
        for t in tasks {
            t.id.hash(h);
            t.title.hash(h);
            (t.status as u8).hash(h);
            t.created_at.hash(h);
            t.items.len().hash(h);
            t.collected_count().hash(h);
        }
    })
}

/// Что уже построено. `needs_build` отвечает на вопрос «перестраивать ли модель»,
/// `set` запоминает отпечаток построенной. Отдельный тип — чтобы решение проверялось
/// тестом без окна: `MainWindow` в тестах приложения не создаётся (нужен бэкенд).
#[derive(Default)]
pub struct Built {
    rolls: Option<u64>,
}

impl Built {
    pub fn needs_build(&self, sig: u64) -> bool {
        self.rolls != Some(sig)
    }

    pub fn set(&mut self, sig: u64) {
        self.rolls = Some(sig);
    }

    pub fn rolls(&self) -> Option<u64> {
        self.rolls
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use neurocore::model::*;

    fn roll(id: &str) -> Roll {
        Roll {
            id: id.to_string(),
            name: "Ткань".to_string(),
            color: "синий".to_string(),
            batch: "П-1".to_string(),
            length_m: 40.0,
            weight_kg: 0.0,
            location: Location {
                container: "К01".to_string(),
                storage: StorageKind::Rack,
                section: 1,
                level: 1,
                note: String::new(),
            },
            notes: String::new(),
            status: RollStatus::AtPlace,
            created_at: 0,
            updated_at: 0,
        }
    }

    #[test]
    fn tasks_sig_reacts_to_filter() {
        let t: Vec<neurocore::Task> = Vec::new();
        let base = super::tasks_sig(&t, 7, "", false);
        assert_ne!(base, super::tasks_sig(&t, 7, "заказ", false), "запрос не влияет");
        assert_ne!(base, super::tasks_sig(&t, 7, "", true), "флаг не влияет");
        assert_eq!(base, super::tasks_sig(&t, 7, "", false), "одинаковые данные — одинаковый отпечаток");
    }

    #[test]
    fn rolls_sig_ignores_untouched_rows() {
        let mut rolls = vec![roll("Р-1"), roll("Р-2")];
        let sel = BTreeSet::new();
        let before = rolls_sig(&rolls, &sel, "", 7);
        assert_eq!(before, rolls_sig(&rolls, &sel, "", 7));
        rolls[1].status = RollStatus::Issued;
        assert_ne!(before, rolls_sig(&rolls, &sel, "", 7));
    }

    #[test]
    fn rolls_sig_reacts_to_filter_and_selection() {
        let rolls = vec![roll("Р-1")];
        let base = rolls_sig(&rolls, &BTreeSet::new(), "", 7);
        assert_ne!(base, rolls_sig(&rolls, &BTreeSet::new(), "син", 7));
        let mut sel = BTreeSet::new();
        sel.insert("Р-1".to_string());
        assert_ne!(base, rolls_sig(&rolls, &sel, "", 7));
    }

    #[test]
    fn territory_sig_reacts_to_distance_change() {
        let mut t = neurocore::territory::seed_territory();
        let before = territory_sig(&t);
        if let Some(e) = t.edges.first_mut() {
            e.distance_m += 1.0;
        }
        assert_ne!(before, territory_sig(&t));
    }

    #[test]
    fn built_skips_repeat_and_accepts_change() {
        let mut b = Built::default();
        assert!(b.needs_build(11), "первый раз строить надо");
        b.set(11);
        assert!(!b.needs_build(11), "те же данные — строить не надо");
        assert!(b.needs_build(12), "данные изменились — строить надо");
        assert_eq!(b.rolls(), Some(11), "set запоминает только переданный отпечаток");
    }
}
