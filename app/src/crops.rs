//! Сбор кропов этикеток для будущего дообучения (PLAN A15–A17).
//!
//! Кроп — 96×48 в оттенках серого, PGM без сжатия (~4,6 КБ): это вход
//! распознающей головы. Одинаковые кропы не дублируются (A16): имя файла —
//! хэш содержимого. Запись прекращается по лимиту каталога, чтобы сбор не съел
//! телефон (A17: дообучение не должно мешать работе).

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use image::{DynamicImage, GrayImage};

pub const CROP_W: u32 = 96;
pub const CROP_H: u32 = 48;
/// Лимит каталога кропов: 150 МБ ≈ 32 тыс. кадров.
pub const MAX_BYTES: u64 = 150 * 1024 * 1024;

/// Каталог кропов с учётом уже занятого места.
pub struct CropStore {
    dir: PathBuf,
    bytes: u64,
    max_bytes: u64,
    saved: u64,
}

impl CropStore {
    pub fn open(dir: PathBuf, max_bytes: u64) -> CropStore {
        let _ = std::fs::create_dir_all(&dir);
        let bytes = dir
            .read_dir()
            .map(|it| {
                it.filter_map(Result::ok)
                    .filter_map(|e| e.metadata().ok())
                    .map(|m| m.len())
                    .sum()
            })
            .unwrap_or(0);
        CropStore { dir, bytes, max_bytes, saved: 0 }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn stored_bytes(&self) -> u64 {
        self.bytes
    }

    pub fn saved(&self) -> u64 {
        self.saved
    }

    /// Сохранить кроп. `None` — дубликат, лимит исчерпан или запись не удалась.
    pub fn save(&mut self, img: &DynamicImage) -> Option<PathBuf> {
        let gray = label_crop(img);
        let bytes = pgm_bytes(&gray);
        let size = bytes.len() as u64;
        if self.bytes + size > self.max_bytes {
            return None;
        }
        let path = self.dir.join(format!("{:016x}.pgm", crop_hash(gray.as_raw())));
        if path.exists() {
            return None;
        }
        std::fs::write(&path, &bytes).ok()?;
        self.bytes += size;
        self.saved += 1;
        Some(path)
    }
}

static STORE: Mutex<Option<CropStore>> = Mutex::new(None);

pub fn init(data_dir: &Path) {
    let store = CropStore::open(data_dir.join("crops"), MAX_BYTES);
    *STORE.lock().unwrap_or_else(|e| e.into_inner()) = Some(store);
}

pub fn saved_count() -> u64 {
    STORE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(CropStore::saved)
        .unwrap_or(0)
}

pub fn stored_bytes() -> u64 {
    STORE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(CropStore::stored_bytes)
        .unwrap_or(0)
}

/// Сохранить кроп в общий каталог приложения.
pub fn save(img: &DynamicImage) -> Option<PathBuf> {
    STORE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()
        .and_then(|s| s.save(img))
}

/// Хэш содержимого кропа: одинаковые этикетки дают одинаковое имя файла.
fn crop_hash(px: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in px {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    h
}

/// Кроп этикетки 96×48 в оттенках серого.
pub fn label_crop(img: &DynamicImage) -> GrayImage {
    image::imageops::resize(
        &img.to_luma8(),
        CROP_W,
        CROP_H,
        image::imageops::FilterType::Triangle,
    )
}

/// PGM (P5): короткий заголовок и сырые пиксели, без кодеков.
pub fn pgm_bytes(gray: &GrayImage) -> Vec<u8> {
    let mut out = format!("P5\n{} {}\n255\n", gray.width(), gray.height()).into_bytes();
    out.extend_from_slice(gray.as_raw());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("crops-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn test_image(seed: u8) -> DynamicImage {
        DynamicImage::ImageRgb8(image::RgbImage::from_fn(300, 200, |x, y| {
            image::Rgb([(x as u8).wrapping_add(seed), (y as u8).wrapping_add(seed), 90])
        }))
    }

    #[test]
    fn crop_is_96x48_gray() {
        let g = label_crop(&test_image(1));
        assert_eq!((g.width(), g.height()), (CROP_W, CROP_H));
        let raw = pgm_bytes(&g);
        assert!(raw.starts_with(b"P5\n96 48\n255\n"));
        let header = b"P5\n96 48\n255\n".len();
        assert_eq!(raw.len(), header + (CROP_W * CROP_H) as usize);
    }

    #[test]
    fn same_label_saved_once() {
        let dir = temp_dir("dedup");
        let mut store = CropStore::open(dir.clone(), MAX_BYTES);
        let img = test_image(7);
        assert!(store.save(&img).is_some(), "первый кроп должен сохраниться");
        assert!(store.save(&img).is_none(), "дубликат не должен писаться");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        assert_eq!(store.saved(), 1);
    }

    #[test]
    fn different_labels_are_kept() {
        let dir = temp_dir("diff");
        let mut store = CropStore::open(dir.clone(), MAX_BYTES);
        assert!(store.save(&test_image(1)).is_some());
        assert!(store.save(&test_image(40)).is_some());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
    }

    #[test]
    fn limit_stops_writing() {
        let dir = temp_dir("limit");
        let mut store = CropStore::open(dir.clone(), 100);
        assert!(store.save(&test_image(3)).is_none(), "лимит должен остановить запись");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        assert_eq!(store.stored_bytes(), 0);
    }
}
