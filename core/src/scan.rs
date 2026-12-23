//! Накопление результатов сканирования этикетки.
//!
//! Камера даёт десятки кадров в секунду, и каждый кадр распознаёт поля немного иначе.
//! Показывать «последний кадр» бессмысленно: нужное значение мелькает и тут же
//! перезаписывается. Здесь кадры копятся, по каждому полю выбирается самое частое
//! (при равенстве — самое уверенное) значение, а когда набраны все обязательные поля
//! с достаточной поддержкой, набор фиксируется и уходит пользователю на подтверждение.

use crate::label::{format_meters, LabelParse};

/// Минимальная поддержка значения, чтобы считать его надёжным.
pub const MIN_SUPPORT: u32 = 3;

#[derive(Clone, Debug, Default)]
struct Vote {
    value: String,
    count: u32,
    best_conf: f64,
    last: u32,
}

#[derive(Default)]
struct FieldVotes {
    votes: Vec<Vote>,
    seen: u32,
}

impl FieldVotes {
    fn push(&mut self, value: &str, conf: f64) {
        if value.trim().is_empty() {
            return;
        }
        self.seen += 1;
        if let Some(v) = self.votes.iter_mut().find(|v| v.value == value) {
            v.count += 1;
            v.best_conf = v.best_conf.max(conf);
            v.last = self.seen;
            return;
        }
        self.votes.push(Vote {
            value: value.to_string(),
            count: 1,
            best_conf: conf,
            last: self.seen,
        });
    }

    /// Самое поддерживаемое значение; при равенстве — более уверенное, затем более свежее.
    fn best(&self) -> Option<&Vote> {
        self.votes.iter().max_by(|a, b| {
            a.count
                .cmp(&b.count)
                .then(a.best_conf.partial_cmp(&b.best_conf).unwrap_or(std::cmp::Ordering::Equal))
                .then(a.last.cmp(&b.last))
        })
    }
}

/// Итог накопления: значения, поддержка и готовность к фиксации.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScanSupport {
    pub frames: u32,
    pub name: Option<(String, u32)>,
    pub color: Option<(String, u32)>,
    pub meters: Option<(f64, u32)>,
}

impl ScanSupport {
    /// Все обязательные поля набраны с поддержкой не меньше `MIN_SUPPORT`.
    pub fn ready(&self) -> bool {
        let ok = |p: &Option<(String, u32)>| p.as_ref().map(|(_, c)| *c >= MIN_SUPPORT).unwrap_or(false);
        let ok_m = |p: &Option<(f64, u32)>| p.as_ref().map(|(_, c)| *c >= MIN_SUPPORT).unwrap_or(false);
        ok(&self.name) && ok(&self.color) && ok_m(&self.meters)
    }

    /// Человекочитаемое пояснение «чему подтверждает пользователь».
    pub fn describe(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if let Some((v, c)) = &self.name {
            parts.push(format!("ткань «{}» — {} из {} кадров", v, c, self.frames));
        }
        if let Some((v, c)) = &self.color {
            parts.push(format!("цвет «{}» — {} из {}", v, c, self.frames));
        }
        if let Some((v, c)) = &self.meters {
            parts.push(format!("метраж {} м — {} из {}", format_meters(*v), c, self.frames));
        }
        if parts.is_empty() {
            String::new()
        } else {
            format!("Накоплено: {}", parts.join("; "))
        }
    }
}

/// Накопитель кадров сканера.
#[derive(Default)]
pub struct ScanAccumulator {
    frames: u32,
    name: FieldVotes,
    color: FieldVotes,
    meters: FieldVotes,
    frozen: Option<LabelParse>,
}

impl ScanAccumulator {
    pub fn new() -> Self {
        Self::default()
    }

    /// Сброс перед новым сканированием.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn is_frozen(&self) -> bool {
        self.frozen.is_some()
    }

    pub fn frozen(&self) -> Option<&LabelParse> {
        self.frozen.as_ref()
    }

    /// Добавляет результат кадра. После фиксации кадры игнорируются.
    pub fn push(&mut self, fields: &LabelParse, confidence: f64) {
        if self.frozen.is_some() {
            return;
        }
        self.frames += 1;
        self.name.push(&fields.name, confidence);
        self.color.push(&fields.color, confidence);
        if let Some(m) = fields.meters {
            // Метраж округляем до 0,1 м: мелкие расхождения OCR не должны плодить варианты.
            let key = format_meters(m);
            self.meters.push(&key, confidence);
        }
    }

    pub fn frames(&self) -> u32 {
        self.frames
    }

    fn meters_value(&self, key: &str) -> Option<f64> {
        key.replace(',', ".").parse::<f64>().ok()
    }

    /// Текущие лучшие значения по каждому полю.
    pub fn best(&self) -> LabelParse {
        LabelParse {
            name: self.name.best().map(|v| v.value.clone()).unwrap_or_default(),
            color: self.color.best().map(|v| v.value.clone()).unwrap_or_default(),
            meters: self
                .meters
                .best()
                .and_then(|v| self.meters_value(&v.value)),
            raw: Vec::new(),
        }
    }

    pub fn support(&self) -> ScanSupport {
        ScanSupport {
            frames: self.frames,
            name: self.name.best().map(|v| (v.value.clone(), v.count)),
            color: self.color.best().map(|v| (v.value.clone(), v.count)),
            meters: self
                .meters
                .best()
                .map(|v| (self.meters_value(&v.value).unwrap_or(0.0), v.count)),
        }
    }

    /// Автофиксация: только когда все обязательные поля набраны надёжно.
    /// Возвращает true, если значения зафиксированы этим вызовом.
    pub fn freeze_if_ready(&mut self) -> bool {
        if self.frozen.is_some() || !self.support().ready() {
            return false;
        }
        self.freeze();
        true
    }

    /// Ручная фиксация: фиксирует текущие лучшие значения, даже если часть полей пуста.
    pub fn freeze(&mut self) -> LabelParse {
        if let Some(f) = &self.frozen {
            return f.clone();
        }
        let best = self.best();
        self.frozen = Some(best.clone());
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(name: &str, color: &str, meters: Option<f64>) -> LabelParse {
        LabelParse {
            name: name.to_string(),
            color: color.to_string(),
            meters,
            raw: Vec::new(),
        }
    }

    #[test]
    fn best_value_wins_over_last_frame() {
        let mut acc = ScanAccumulator::new();
        for _ in 0..4 {
            acc.push(&parse("Футер", "синий", Some(50.0)), 0.8);
        }
        // Мусорный кадр приходит последним — он не должен перебивать большинство.
        acc.push(&parse("Футерр", "синий", Some(50.0)), 0.9);
        let best = acc.best();
        assert_eq!(best.name, "Футер");
        assert_eq!(best.meters, Some(50.0));
    }

    #[test]
    fn confidence_breaks_tie() {
        let mut acc = ScanAccumulator::new();
        acc.push(&parse("Футер", "синий", None), 0.55);
        acc.push(&parse("Флис", "синий", None), 0.95);
        assert_eq!(acc.best().name, "Флис");
    }

    #[test]
    fn completes_freezes_automatically() {
        let mut acc = ScanAccumulator::new();
        for _ in 0..2 {
            acc.push(&parse("Футер", "синий", Some(50.0)), 0.8);
        }
        assert!(!acc.freeze_if_ready(), "двух кадров мало");
        acc.push(&parse("Футер", "синий", Some(50.0)), 0.8);
        assert!(acc.freeze_if_ready(), "три кадра — фиксируем");
        assert!(acc.is_frozen());
        // После фиксации кадры игнорируются.
        acc.push(&parse("Другое", "красный", Some(10.0)), 0.99);
        assert_eq!(acc.frozen().unwrap().name, "Футер");
        assert!(!acc.freeze_if_ready());
    }

    #[test]
    fn partial_values_do_not_autofreeze_but_manual_works() {
        let mut acc = ScanAccumulator::new();
        for _ in 0..5 {
            acc.push(&parse("Футер", "", Some(50.0)), 0.8);
        }
        assert!(!acc.support().ready(), "цвет не набран");
        assert!(!acc.freeze_if_ready(), "автофиксации быть не должно");
        let f = acc.freeze();
        assert_eq!(f.name, "Футер");
        assert_eq!(f.color, "", "цвет остаётся пустым — допишет пользователь");
        assert!(acc.is_frozen());
    }

    #[test]
    fn support_describes_frames() {
        let mut acc = ScanAccumulator::new();
        for _ in 0..7 {
            acc.push(&parse("Футер", "синий", Some(50.0)), 0.8);
        }
        let d = acc.support().describe();
        assert!(d.contains("7 из 7"), "{d}");
        assert!(d.contains("50"), "{d}");
    }

    #[test]
    fn reset_clears_state() {
        let mut acc = ScanAccumulator::new();
        acc.push(&parse("Футер", "синий", Some(50.0)), 0.8);
        acc.freeze();
        acc.reset();
        assert!(!acc.is_frozen());
        assert_eq!(acc.frames(), 0);
        assert_eq!(acc.best().name, "");
    }
}
