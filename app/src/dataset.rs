//! Датасет подтверждённых этикеток и обучение на устройстве (PLAN A15–A17).
//!
//! Механизм выбран расчётом (см. `docs/CONTEXT.md`): адаптивная коррекция
//! словаря по подтверждённым полям, а не дообучение CTC-головы — у `ort` нет
//! градиентов, а корректор даёт выигрыш на типичных ошибках при нулевой
//! задержке распознавания.
//!
//! Данные: кроп 96×48 (PGM, ~4,6 КБ) и поля, которые человек подтвердил при
//! сохранении ролика. Хранение только на устройстве. Лимит задаётся в
//! настройках, при переполнении вытесняются самые старые записи.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use image::GrayImage;

pub const CROP_W: u32 = 96;
pub const CROP_H: u32 = 48;
/// Слово попадает в словарь коррекции после стольких подтверждений.
pub const MIN_FREQ: u32 = 3;

#[derive(Clone, Debug, PartialEq)]
pub struct Example {
    pub hash: u64,
    pub name: String,
    pub color: String,
    pub meters: Option<f64>,
    pub ts: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordOutcome {
    /// Записано новое подтверждение.
    Added,
    /// Такой кроп уже есть — повторно не пишем и не считаем как новое слово.
    Duplicate,
    /// Лимит нулевой или запись невозможна.
    Rejected,
}

/// Словарь подтверждённых слов с частотами.
#[derive(Clone, Debug, Default)]
pub struct Vocab {
    words: HashMap<String, u32>,
}

impl Vocab {
    pub fn len(&self) -> usize {
        self.words.len()
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    pub fn freq(&self, word: &str) -> u32 {
        self.words.get(&word.to_lowercase()).copied().unwrap_or(0)
    }

    /// Исправление распознанного слова по подтверждённому словарю.
    ///
    /// Правим только близкие опечатки и только когда слово подтверждено
    /// несколько раз: цена ошибки выше выигрыша от лишней правки.
    pub fn correct(&self, raw: &str) -> Option<String> {
        let src = raw.trim();
        if src.is_empty() {
            return None;
        }
        let low = src.to_lowercase();
        if self.words.contains_key(&low) {
            return None;
        }
        let max_dist = match low.chars().count() {
            0..=4 => return None,
            5..=8 => 1,
            _ => 2,
        };
        let mut best: Option<(usize, &String)> = None;
        let mut tie = false;
        for (word, freq) in &self.words {
            if *freq < MIN_FREQ {
                continue;
            }
            let d = levenshtein(&low, word);
            if d == 0 || d > max_dist {
                continue;
            }
            match best {
                None => best = Some((d, word)),
                Some((bd, _)) if d < bd => {
                    best = Some((d, word));
                    tie = false;
                }
                Some((bd, _)) if d == bd => tie = true,
                _ => {}
            }
        }
        if tie {
            return None;
        }
        best.map(|(_, word)| restore_case(src, word))
    }
}

fn restore_case(src: &str, word: &str) -> String {
    let upper = src.chars().filter(|c| c.is_alphabetic()).all(char::is_uppercase);
    let first_upper = src.chars().next().map(char::is_uppercase).unwrap_or(false);
    if upper && src.chars().count() > 1 {
        word.to_uppercase()
    } else if first_upper {
        let mut it = word.chars();
        match it.next() {
            Some(c) => c.to_uppercase().collect::<String>() + it.as_str(),
            None => word.to_string(),
        }
    } else {
        word.to_string()
    }
}

pub fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0usize; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// Затраты обучения для подписи на экране сканера.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LearningCost {
    pub cpu_percent: u32,
    pub mem_bytes: u64,
}

pub struct Dataset {
    dir: PathBuf,
    limit_bytes: u64,
    examples: Vec<Example>,
    bytes: u64,
    vocab: Vocab,
    window_start: Instant,
    window_spent: Duration,
    cpu_percent: u32,
}

impl Dataset {
    pub fn open(dir: PathBuf, limit_bytes: u64) -> Dataset {
        let _ = std::fs::create_dir_all(&dir);
        let examples = read_labels(&dir.join("labels.tsv"));
        let mut ds = Dataset {
            dir,
            limit_bytes,
            examples,
            bytes: 0,
            vocab: Vocab::default(),
            window_start: Instant::now(),
            window_spent: Duration::ZERO,
            cpu_percent: 0,
        };
        ds.bytes = ds.disk_bytes();
        ds.rebuild_vocab();
        ds.evict();
        ds
    }

    pub fn limit_bytes(&self) -> u64 {
        self.limit_bytes
    }

    pub fn set_limit_bytes(&mut self, limit: u64) {
        self.limit_bytes = limit;
        self.evict();
    }

    pub fn examples(&self) -> &[Example] {
        &self.examples
    }

    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    pub fn vocab(&self) -> &Vocab {
        &self.vocab
    }

    fn disk_bytes(&self) -> u64 {
        let labels = std::fs::metadata(self.dir.join("labels.tsv"))
            .map(|m| m.len())
            .unwrap_or(0);
        let crops: u64 = self
            .examples
            .iter()
            .map(|e| std::fs::metadata(self.crop_path(e.hash)).map(|m| m.len()).unwrap_or(0))
            .sum();
        labels + crops
    }

    fn crop_path(&self, hash: u64) -> PathBuf {
        self.dir.join(format!("{hash:016x}.pgm"))
    }

    /// Записать подтверждённую пару. Кроп пишется один раз на хэш.
    pub fn record(
        &mut self,
        crop: &GrayImage,
        name: &str,
        color: &str,
        meters: Option<f64>,
        ts: i64,
    ) -> RecordOutcome {
        if self.limit_bytes == 0 || (name.trim().is_empty() && color.trim().is_empty()) {
            return RecordOutcome::Rejected;
        }
        let started = Instant::now();
        let hash = crop_hash(crop.as_raw());
        if self.examples.iter().any(|e| e.hash == hash) {
            return RecordOutcome::Duplicate;
        }
        let bytes = pgm_bytes(crop);
        let size = bytes.len() as u64;
        if self.bytes + size > self.limit_bytes {
            // Освобождаем место до добавления: лимит не превышается никогда.
            while self.bytes + size > self.limit_bytes && !self.examples.is_empty() {
                self.evict_oldest();
            }
            if self.bytes + size > self.limit_bytes {
                return RecordOutcome::Rejected;
            }
        }
        if std::fs::write(self.crop_path(hash), &bytes).is_err() {
            return RecordOutcome::Rejected;
        }
        let ex = Example {
            hash,
            name: name.trim().to_string(),
            color: color.trim().to_string(),
            meters,
            ts,
        };
        self.append_label(&ex);
        self.bytes += size;
        self.examples.push(ex);
        self.rebuild_vocab();
        self.window_spent += started.elapsed();
        RecordOutcome::Added
    }

    /// Раз в секунду: пересчитать процент ЦП, потраченного на обучение.
    pub fn tick_cost(&mut self) -> LearningCost {
        let elapsed = self.window_start.elapsed();
        if elapsed >= Duration::from_secs(1) {
            let spent = self.window_spent.as_millis() as u32;
            let total = elapsed.as_millis().max(1) as u32;
            self.cpu_percent = (spent.saturating_mul(100) / total).min(100);
            self.window_spent = Duration::ZERO;
            self.window_start = Instant::now();
        }
        self.cost()
    }

    pub fn cost(&self) -> LearningCost {
        LearningCost { cpu_percent: self.cpu_percent, mem_bytes: self.bytes }
    }

    fn append_label(&self, ex: &Example) {
        use std::io::Write;
        let path = self.dir.join("labels.tsv");
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let meters = ex.meters.map(|m| format!("{m}")).unwrap_or_default();
            let _ = writeln!(f, "{:016x}\t{}\t{}\t{}\t{}", ex.hash, ex.name, ex.color, meters, ex.ts);
        }
    }

    fn rewrite_labels(&self) {
        let mut out = String::new();
        for e in &self.examples {
            let meters = e.meters.map(|m| format!("{m}")).unwrap_or_default();
            out.push_str(&format!("{:016x}\t{}\t{}\t{}\t{}\n", e.hash, e.name, e.color, meters, e.ts));
        }
        let _ = std::fs::write(self.dir.join("labels.tsv"), out);
    }

    fn evict_oldest(&mut self) {
        let oldest = self
            .examples
            .iter()
            .enumerate()
            .min_by_key(|(_, e)| e.ts)
            .map(|(i, _)| i);
        if let Some(i) = oldest {
            let ex = self.examples.remove(i);
            let path = self.crop_path(ex.hash);
            if let Ok(meta) = std::fs::metadata(&path) {
                self.bytes = self.bytes.saturating_sub(meta.len());
            }
            let _ = std::fs::remove_file(path);
            self.rewrite_labels();
            self.rebuild_vocab();
        }
    }

    fn evict(&mut self) {
        while self.bytes > self.limit_bytes && !self.examples.is_empty() {
            self.evict_oldest();
        }
    }

    fn rebuild_vocab(&mut self) {
        let mut words: HashMap<String, u32> = HashMap::new();
        for e in &self.examples {
            for w in words_of(&e.name).into_iter().chain(words_of(&e.color)) {
                *words.entry(w).or_insert(0) += 1;
            }
        }
        self.vocab = Vocab { words };
    }
}

fn words_of(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 4)
        .map(|w| w.to_lowercase())
        .collect()
}

fn read_labels(path: &Path) -> Vec<Example> {
    let mut out = Vec::new();
    let Ok(text) = std::fs::read_to_string(path) else {
        return out;
    };
    for line in text.lines() {
        let mut it = line.split('\t');
        let (Some(h), Some(name), Some(color), Some(meters), Some(ts)) =
            (it.next(), it.next(), it.next(), it.next(), it.next())
        else {
            continue;
        };
        let Ok(hash) = u64::from_str_radix(h, 16) else {
            continue;
        };
        out.push(Example {
            hash,
            name: name.to_string(),
            color: color.to_string(),
            meters: meters.parse::<f64>().ok(),
            ts: ts.parse::<i64>().unwrap_or(0),
        });
    }
    out
}

fn crop_hash(px: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in px {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    h
}

pub fn label_crop(img: &image::DynamicImage) -> GrayImage {
    image::imageops::resize(
        &img.to_luma8(),
        CROP_W,
        CROP_H,
        image::imageops::FilterType::Triangle,
    )
}

pub fn pgm_bytes(gray: &GrayImage) -> Vec<u8> {
    let mut out = format!("P5\n{} {}\n255\n", gray.width(), gray.height()).into_bytes();
    out.extend_from_slice(gray.as_raw());
    out
}

static DATASET: Mutex<Option<Dataset>> = Mutex::new(None);
static AUTOTRAIN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Переключатель «Автообучение» из настроек (по умолчанию включён).
pub fn set_autotrain(on: bool) {
    AUTOTRAIN.store(on, std::sync::atomic::Ordering::SeqCst);
}

pub fn autotrain_enabled() -> bool {
    AUTOTRAIN.load(std::sync::atomic::Ordering::SeqCst)
}

pub fn init(data_dir: &Path, limit_bytes: u64) {
    *DATASET.lock().unwrap_or_else(|e| e.into_inner()) =
        Some(Dataset::open(data_dir.join("dataset"), limit_bytes));
}

pub fn set_limit_bytes(limit: u64) {
    if let Some(ds) = DATASET.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        ds.set_limit_bytes(limit);
    }
}

pub fn record(crop: &GrayImage, name: &str, color: &str, meters: Option<f64>, ts: i64) -> RecordOutcome {
    DATASET
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()
        .map(|ds| ds.record(crop, name, color, meters, ts))
        .unwrap_or(RecordOutcome::Rejected)
}

/// Исправление слова по подтверждённому словарю (пусто — нечего менять).
pub fn correct(raw: &str) -> Option<String> {
    DATASET
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|ds| ds.vocab().correct(raw))
}

/// Подпись об автообучении на экране сканера (PLAN §3): в рабочем режиме без
/// цифр, в режиме эксперта с фактическими затратами.
pub fn note(expert: bool, cost: LearningCost) -> String {
    if expert {
        format!(
            "Включено автообучение, затраты ЦП: {}%, ОЗУ: {} МБ. Для экономии батареи и ресурсов отключите в настройках",
            cost.cpu_percent,
            cost.mem_bytes / (1024 * 1024)
        )
    } else {
        "Автообучение включено. Для экономии батареи и ресурсов отключите в настройках".to_string()
    }
}

pub fn tick_cost() -> LearningCost {
    DATASET
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()
        .map(|ds| ds.tick_cost())
        .unwrap_or_default()
}

pub fn stats() -> (usize, u64) {
    DATASET
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|ds| (ds.examples().len(), ds.bytes()))
        .unwrap_or((0, 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("dataset-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn crop(seed: u8) -> GrayImage {
        GrayImage::from_fn(CROP_W, CROP_H, |x, y| {
            image::Luma([(x as u8).wrapping_mul(3).wrapping_add(seed).wrapping_add(y as u8)])
        })
    }

    #[test]
    fn same_crop_is_not_counted_twice() {
        let dir = temp_dir("dup");
        let mut ds = Dataset::open(dir.clone(), 10 * 1024 * 1024);
        assert_eq!(ds.record(&crop(1), "Футер", "синий", Some(50.0), 10), RecordOutcome::Added);
        assert_eq!(ds.record(&crop(1), "Футер", "синий", Some(50.0), 11), RecordOutcome::Duplicate);
        assert_eq!(ds.examples().len(), 1);
    }

    #[test]
    fn limit_evicts_oldest_and_never_exceeds() {
        let dir = temp_dir("evict");
        let one = pgm_bytes(&crop(0)).len() as u64;
        let mut ds = Dataset::open(dir.clone(), one * 2 + 10);
        ds.record(&crop(1), "Футер", "синий", None, 100);
        ds.record(&crop(2), "Кулирка", "белый", None, 200);
        ds.record(&crop(3), "Интерлок", "серый", None, 300);
        assert!(ds.examples().len() <= 2, "лимит превышен: {} примеров", ds.examples().len());
        assert!(ds.bytes() <= ds.limit_bytes());
        assert!(!ds.examples().iter().any(|e| e.ts == 100), "самый старый должен вытесняться");
    }

    #[test]
    fn zero_limit_rejects_everything() {
        let dir = temp_dir("zero");
        let mut ds = Dataset::open(dir.clone(), 0);
        assert_eq!(ds.record(&crop(1), "Футер", "синий", None, 1), RecordOutcome::Rejected);
        assert!(ds.examples().is_empty());
    }

    #[test]
    fn confirmed_word_fixes_close_typo() {
        let dir = temp_dir("fix");
        let mut ds = Dataset::open(dir.clone(), 10 * 1024 * 1024);
        for (i, ts) in [1, 2, 3].iter().enumerate() {
            ds.record(&crop(i as u8 + 1), "Футер", "синий", None, *ts);
        }
        let v = ds.vocab();
        assert_eq!(v.correct("Фугер").as_deref(), Some("Футер"), "опечатка не исправлена");
        assert_eq!(v.correct("Футер"), None, "известное слово не трогаем");
        assert_eq!(v.correct("ФУГЕР").as_deref(), Some("ФУТЕР"), "регистр потерян");
    }

    #[test]
    fn rare_word_does_not_rewrite_result() {
        let dir = temp_dir("rare");
        let mut ds = Dataset::open(dir.clone(), 10 * 1024 * 1024);
        ds.record(&crop(1), "Футер", "синий", None, 1);
        ds.record(&crop(2), "Футер", "синий", None, 2);
        assert_eq!(ds.vocab().freq("футер"), 2);
        assert_eq!(ds.vocab().correct("Фугер"), None, "ниже порога подтверждений не правим");
    }

    #[test]
    fn distant_or_short_words_are_untouched() {
        let dir = temp_dir("distant");
        let mut ds = Dataset::open(dir.clone(), 10 * 1024 * 1024);
        for (i, ts) in [1, 2, 3].iter().enumerate() {
            ds.record(&crop(i as u8 + 1), "Интерлок", "белый", None, *ts);
        }
        let v = ds.vocab();
        assert_eq!(v.correct("Кулирка"), None, "далёкое слово не подменяем");
        assert_eq!(v.correct("Интер"), None, "короткие слова не правим");
    }

    #[test]
    fn survives_reopen() {
        let dir = temp_dir("reopen");
        {
            let mut ds = Dataset::open(dir.clone(), 10 * 1024 * 1024);
            ds.record(&crop(5), "Футер", "синий", Some(42.5), 7);
        }
        let ds = Dataset::open(dir.clone(), 10 * 1024 * 1024);
        assert_eq!(ds.examples().len(), 1);
        assert_eq!(ds.examples()[0].name, "Футер");
        assert_eq!(ds.examples()[0].meters, Some(42.5));
    }

    #[test]
    fn note_hides_numbers_in_work_mode() {
        let cost = LearningCost { cpu_percent: 7, mem_bytes: 3 * 1024 * 1024 };
        let work = note(false, cost);
        assert!(work.contains("Автообучение включено"));
        assert!(!work.contains('%'), "в рабочем режиме без цифр: {work}");
        assert!(!work.contains("МБ"), "в рабочем режиме без цифр: {work}");
        let expert = note(true, cost);
        assert!(expert.contains("ЦП: 7%"), "нет затрат ЦП: {expert}");
        assert!(expert.contains("ОЗУ: 3 МБ"), "нет затрат ОЗУ: {expert}");
    }

    #[test]
    fn levenshtein_is_sane() {
        assert_eq!(levenshtein("футер", "фугер"), 1);
        assert_eq!(levenshtein("", "abc"), 3);
        assert_eq!(levenshtein("abc", "abc"), 0);
    }
}
