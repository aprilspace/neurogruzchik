//! OCR этикетки ролика: встроенные модели PP-OCRv6 (детектор + кириллический
//! распознаватель) на ONNX Runtime (`crate::ocr_ort`). Работает в отдельном потоке.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::Instant;

use geo_types::{Coord, LineString, Polygon};
use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView, GrayImage, RgbImage};
use neurocore::label::{parse_label, LabelLine, LabelParse};
use crate::ocr_port::engine::OcrResult;

use crate::ocr_ort::OcrOrt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScanSource {
    Camera,
    Photo,
}

#[derive(Clone, Debug)]
pub struct RgbaFrame {
    pub pixels: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug)]
pub struct ScanUpdate {
    pub source: ScanSource,
    pub fields: LabelParse,
    pub preview: Option<RgbaFrame>,
    pub error: Option<String>,
    pub elapsed_ms: u128,
    /// Результат перечитан облаком (PLAN §4.2): локально разобрано было мало полей.
    pub cloud: bool,
    /// Кадр обрабатывался дольше 6 с: камера пропускает кадры (A32).
    pub slow: bool,
    /// Кроп 96×48 разобранного кадра — пара к подтверждённым полям (A15–A17).
    pub crop: Option<image::GrayImage>,
}

pub enum OcrJob {
    Camera { rgb: Vec<u8>, width: u32, height: u32 },
    Photo { path: PathBuf },
    /// Создать и разогреть движок, не тратя кадр: отправляется при открытии
    /// экрана сканера (этап A, A14).
    WarmUp,
    /// Освободить движок (две сессии ORT с весами): уход со сканера, фон,
    /// долгий простой. Следующий кадр соберёт движок заново.
    Release,
}

#[derive(Clone)]
pub struct OcrHandle {
    tx: Sender<OcrJob>,
    /// Движок уже освобождён: повторные `release` не засоряют очередь.
    released: Arc<AtomicBool>,
}

impl OcrHandle {
    fn send(&self, job: OcrJob) {
        self.released.store(false, Ordering::SeqCst);
        let _ = self.tx.send(job);
    }

    pub fn submit_camera(&self, rgb: Vec<u8>, width: u32, height: u32) {
        self.send(OcrJob::Camera { rgb, width, height });
    }

    pub fn submit_photo(&self, path: PathBuf) {
        self.send(OcrJob::Photo { path });
    }

    /// Разогреть движок заранее: сессия ORT и первый прогон уходят в момент,
    /// когда человек только целится камерой (этап A, A14).
    pub fn prewarm(&self) {
        self.send(OcrJob::WarmUp);
    }

    /// Освободить движок: уход со сканера, уход приложения в фон, простой.
    pub fn release(&self) {
        if !self.released.swap(true, Ordering::SeqCst) {
            let _ = self.tx.send(OcrJob::Release);
        }
    }
}

/// Число больших ядер: у big.LITTLE равные куски работы на медленных ядрах
/// только удлиняют барьер (этап A, A29).
fn big_core_count() -> usize {
    let mut freqs: Vec<u64> = Vec::new();
    if let Ok(dir) = std::fs::read_dir("/sys/devices/system/cpu") {
        for e in dir.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let Some(num) = name.strip_prefix("cpu") else { continue };
            if num.is_empty() || !num.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let path = format!("/sys/devices/system/cpu/{name}/cpufreq/cpuinfo_max_freq");
            if let Ok(text) = std::fs::read_to_string(path) {
                if let Ok(v) = text.trim().parse::<u64>() {
                    freqs.push(v);
                }
            }
        }
    }
    if freqs.is_empty() {
        return std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(2);
    }
    let max = freqs.iter().copied().max().unwrap_or(0);
    let big = freqs.iter().filter(|f| **f * 5 >= max * 4).count();
    big.max(1)
}

fn build_engine() -> Result<OcrOrt, String> {
    let big = big_core_count();
    let det_threads = big.clamp(1, 4);
    let rec_threads = (det_threads / 2).max(1);
    // `ort` при неудачной загрузке библиотеки паникует, а не возвращает ошибку:
    // панику в потоке OCR превращаем в сообщение, иначе сканирование молча виснет.
    match std::panic::catch_unwind(|| OcrOrt::build(det_threads, rec_threads)) {
        Ok(Ok(engine)) => Ok(engine),
        Ok(Err(e)) => Err(format!("Не удалось загрузить OCR-модели: {e}")),
        Err(_) => Err("OCR-движок не загрузился: нет библиотеки ONNX Runtime".to_string()),
    }
}

/// Превратить результаты OCR в строки этикетки, выровненные по повороту текста.
pub fn results_to_lines(results: &[OcrResult]) -> Vec<LabelLine> {
    // Угол базовой линии текста по рамкам слов (рамка PaddleOCR идёт вдоль строки).
    let mut sum_cos = 0.0f64;
    let mut sum_sin = 0.0f64;
    let mut weight = 0.0f64;
    for r in results {
        let pts = poly_points(r);
        if pts.len() >= 2 {
            let (dx, dy) = (pts[1].0 - pts[0].0, pts[1].1 - pts[0].1);
            let len = (dx * dx + dy * dy).sqrt();
            if len > 1.0 {
                let a = dy.atan2(dx);
                let w = len * (r.text.chars().count().max(1) as f64);
                sum_cos += a.cos() * w;
                sum_sin += a.sin() * w;
                weight += w;
            }
        }
    }
    let (cos, sin) = if weight > 0.0 {
        let a = sum_sin.atan2(sum_cos);
        (a.cos(), a.sin())
    } else {
        (1.0, 0.0)
    };

    let mut lines = Vec::new();
    for r in results {
        let text = r.text.trim();
        if text.is_empty() {
            continue;
        }
        let pts = poly_points(r);
        if pts.is_empty() {
            continue;
        }
        let (mut cx, mut cy) = (0.0, 0.0);
        for (x, y) in &pts {
            cx += *x;
            cy += *y;
        }
        cx /= pts.len() as f64;
        cy /= pts.len() as f64;
        // Поворачиваем центры так, чтобы строки этикетки стали горизонтальными.
        let u = cx * cos + cy * sin;
        let v = -cx * sin + cy * cos;
        lines.push(LabelLine { text: text.to_string(), x: u, y: v });
    }
    lines
}

fn poly_points(r: &OcrResult) -> Vec<(f64, f64)> {
    let mut pts: Vec<(f64, f64)> = r
        .bounding_box
        .exterior()
        .points()
        .map(|p| (p.x(), p.y()))
        .collect();
    if pts.len() > 1 {
        let first = pts[0];
        let last = *pts.last().unwrap();
        if (first.0 - last.0).abs() < 0.01 && (first.1 - last.1).abs() < 0.01 {
            pts.pop();
        }
    }
    pts
}

/// Ниже этой короткой стороны кадр увеличиваем — мелкий текст распознаётся хуже.
const MIN_SHORT_SIDE: u32 = 700;
/// Больше этого угла наклона считаем не наклоном, а перевёрнутой строкой.
const MAX_DESKEW_DEG: f64 = 80.0;
/// Наклон меньше этого не исправляем: выигрыш меньше ошибки интерполяции.
const MIN_DESKEW_DEG: f64 = 4.0;
/// Полный набор полей этикетки: ткань + цвет + метраж.
const FULL_SCORE: u32 = 7;

/// Страховка по наклону пробуется не чаще раза в 1.5 с, а после серии неудач пауза
/// растёт до 12 с: кадр без этикетки не должен гонять лишние прогоны OCR (принцип 2).
const SKEW_RETRY_MS: u64 = 1500;
const SKEW_MAX_RETRY_MS: u64 = 12_000;
static LAST_SKEW_TRY_MS: AtomicU64 = AtomicU64::new(0);
static SKEW_FAILS: AtomicU32 = AtomicU32::new(0);

fn skew_retry_delay_ms(fails: u32) -> u64 {
    (SKEW_RETRY_MS << fails.min(4)).min(SKEW_MAX_RETRY_MS)
}

fn skew_retry_due(now_ms: u64, last_ms: u64, fails: u32) -> bool {
    last_ms == 0 || now_ms.saturating_sub(last_ms) >= skew_retry_delay_ms(fails)
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
/// Какое значение при повороте кадра оказалось рабочим (кэш между кадрами).
static PREFERRED_ROT: AtomicU32 = AtomicU32::new(0);

/// Поворот, который делает кадр читаемым (для превью: человек видит его так же, как OCR).
pub fn preferred_rotation() -> u32 {
    PREFERRED_ROT.load(Ordering::Relaxed) % 360
}

/// Порядок проверки ориентаций. Без подсказки — как в прошлый раз (кеш поворота).
/// С подсказкой оси первым идёт **весь подсказанный класс**: обе ориентации с нужной
/// осью строк (0° и 180° для горизонтальной), внутри класса сохраняется порядок из
/// кеша; оставшиеся две — после. Полный круг сохраняется всегда, поэтому подсказка
/// может только сэкономить прогон, но не сузить перебор.
fn ordered_rotations(cached: u32, horizontal: Option<bool>) -> [u32; 4] {
    let order = rotation_order(cached);
    let Some(horizontal) = horizontal else {
        return order;
    };
    let wanted = |deg: u32| (deg % 180 == 0) == horizontal;
    let mut out = [0u32; 4];
    let mut n = 0;
    for deg in order {
        if wanted(deg) {
            out[n] = deg;
            n += 1;
        }
    }
    for deg in order {
        if !wanted(deg) {
            out[n] = deg;
            n += 1;
        }
    }
    out
}

/// Ось текстовых строк по профилю проекции: дёшево (десятки тысяч пикселей
/// уменьшенной копии) и без модели. `None` — признаков нет, порядок обычный.
/// Строки текста дают полосы: у «правильной» оси профиль рваный, у поперечной — ровный.
fn rows_are_horizontal(img: &DynamicImage) -> Option<bool> {
    const SIDE: u32 = 192;
    const MIN_RATIO: f32 = 1.6;
    let (w0, h0) = img.dimensions();
    if w0 < 16 || h0 < 16 {
        return None;
    }
    // Выборка по шагу, без ресайза: нужна только статистика полос, а полный
    // ресайз кадра 1280x720 стоил бы миллионы операций на каждый кадр.
    let step = (w0.max(h0) as f32 / SIDE as f32).ceil().max(1.0) as u32;
    let (w, h) = (w0.div_ceil(step) as usize, h0.div_ceil(step) as usize);
    // Копия кадра (2,7 МБ на 1280x720) не нужна: кадр обычно уже RGB.
    let owned;
    let rgb = match img.as_rgb8() {
        Some(r) => r,
        None => {
            owned = img.to_rgb8();
            &owned
        }
    };
    let mut rows = vec![0f32; h];
    let mut cols = vec![0f32; w];
    let mut min = u8::MAX;
    let mut max = 0u8;
    let mut luma = vec![0u8; w * h];
    for (sy, y) in (0..h0).step_by(step as usize).enumerate() {
        for (sx, x) in (0..w0).step_by(step as usize).enumerate() {
            let p = rgb.get_pixel(x, y);
            // Быстрая яркость: зелёный весит больше всего, точность здесь не нужна.
            let v = ((u32::from(p[0]) + 2 * u32::from(p[1]) + u32::from(p[2])) / 4) as u8;
            luma[sy * w + sx] = v;
            min = min.min(v);
            max = max.max(v);
        }
    }
    if max.saturating_sub(min) < 30 {
        return None;
    }
    let threshold = min as f32 + (max as f32 - min as f32) * 0.4;
    for (i, v) in luma.iter().enumerate() {
        if (*v as f32) < threshold {
            rows[i / w] += 1.0;
            cols[i % w] += 1.0;
        }
    }
    let spread = |v: &[f32]| -> f32 {
        let n = v.len() as f32;
        let mean = v.iter().sum::<f32>() / n;
        if mean < 1.0 {
            return 0.0;
        }
        v.iter().map(|x| (x - mean) * (x - mean)).sum::<f32>() / n / (mean * mean)
    };
    let (sr, sc) = (spread(&rows), spread(&cols));
    if sr.max(sc) < 0.2 {
        return None;
    }
    if sr > sc * MIN_RATIO {
        Some(true)
    } else if sc > sr * MIN_RATIO {
        Some(false)
    } else {
        None
    }
}

/// Порядок проверки ориентаций: сначала та, что уже работала, затем остальной круг.
/// Полный круг обязателен — иначе текст, повёрнутый на 90/180/270°, не прочитается.
fn rotation_order(cached: u32) -> [u32; 4] {
    match cached % 360 {
        90 => [90, 0, 180, 270],
        180 => [180, 0, 90, 270],
        270 => [270, 0, 90, 180],
        _ => [0, 90, 180, 270],
    }
}

/// Насколько результат похож на этикетку. Метраж весит больше: он и есть главное поле.
fn parse_score(f: &LabelParse) -> u32 {
    let mut s = 0;
    if !f.name.is_empty() {
        s += 2;
    }
    if !f.color.is_empty() {
        s += 2;
    }
    if f.meters.is_some() {
        s += 3;
    }
    s
}

/// Угол базовой линии текста по рамкам слов, в градусах (−90…90).
pub fn baseline_angle(results: &[OcrResult]) -> f64 {
    let mut sum_cos = 0.0f64;
    let mut sum_sin = 0.0f64;
    let mut weight = 0.0f64;
    for r in results {
        let pts = poly_points(r);
        if pts.len() < 2 {
            continue;
        }
        let (dx, dy) = (pts[1].0 - pts[0].0, pts[1].1 - pts[0].1);
        let len = (dx * dx + dy * dy).sqrt();
        if len <= 8.0 {
            continue;
        }
        let a = dy.atan2(dx);
        let w = len * (r.text.chars().count().max(1) as f64);
        sum_cos += a.cos() * w;
        sum_sin += a.sin() * w;
        weight += w;
    }
    if weight <= 0.0 {
        return 0.0;
    }
    let mut deg = sum_sin.atan2(sum_cos).to_degrees();
    // Перевёрнутая строка даёт угол около ±180 — приводим к наклону.
    if deg > 90.0 {
        deg -= 180.0;
    } else if deg < -90.0 {
        deg += 180.0;
    }
    deg
}

// Учёт пиковой памяти текущего потока для тестов: детерминированная замена секундным
// порогам (QA раунды 12–13). Считается только этот поток, поэтому нагрузка на машину и
// параллельные тесты на результат не влияют.
#[cfg(test)]
mod test_alloc {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    thread_local! {
        static CUR: Cell<usize> = const { Cell::new(0) };
        static PEAK: Cell<usize> = const { Cell::new(0) };
    }

    pub struct Counting;

    fn add(n: usize) {
        CUR.with(|c| {
            let v = c.get() + n;
            c.set(v);
            PEAK.with(|p| {
                if v > p.get() {
                    p.set(v)
                }
            });
        });
    }

    fn sub(n: usize) {
        CUR.with(|c| c.set(c.get().saturating_sub(n)));
    }

    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 {
            add(l.size());
            System.alloc(l)
        }
        unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
            sub(l.size());
            System.dealloc(p, l)
        }
        unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
            add(n);
            sub(l.size());
            System.realloc(p, l, n)
        }
    }

    #[global_allocator]
    static GLOBAL: Counting = Counting;

    pub fn reset() {
        CUR.with(|c| c.set(0));
        PEAK.with(|p| p.set(0));
    }

    /// Пик занятой памяти с момента `reset()`, байты.
    pub fn peak() -> usize {
        PEAK.with(|p| p.get())
    }
}

// Сколько пикселей реально повернула прод-функция: тест `deskew_pass_avoids_frame_rotation`
// опирается на измеренный объём работы, а не на константы фикстуры (QA раунд 12).
#[cfg(test)]
thread_local! {
    pub(crate) static ROTATED_PX: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Поворот на произвольный угол (билинейная интерполяция, фон — белый).
pub fn rotate_arbitrary(img: &DynamicImage, deg: f64) -> DynamicImage {
    // Кадр чаще всего уже RGB: берём его по ссылке, копию делаем только при другой
    // раскладке каналов (копия 1280x720 стоит ~3 мс — docs/CONTEXT.md §0.10).
    let owned;
    let rgb = match img.as_rgb8() {
        Some(r) => r,
        None => {
            owned = img.to_rgb8();
            &owned
        }
    };
    let (w, h) = rgb.dimensions();
    let (wf, hf) = (w as f32, h as f32);
    let ang = (deg as f32).to_radians();
    let (s, c) = (ang.sin(), ang.cos());
    let nw = ((wf * c.abs() + hf * s.abs()).ceil() as u32).max(1);
    let nh = ((wf * s.abs() + hf * c.abs()).ceil() as u32).max(1);
    let (cx, cy) = (wf / 2.0, hf / 2.0);
    let (ncx, ncy) = (nw as f32 / 2.0, nh as f32 / 2.0);
    #[cfg(test)]
    ROTATED_PX.with(|c| c.set(c.get() + u64::from(nw) * u64::from(nh)));
    // Плоские буферы и f32: без проверок границ на каждый пиксель, как в
    // get_pixel/put_pixel, и без f64 в горячем цикле (замер — docs/CONTEXT.md §0.10).
    let src = rgb.as_raw();
    let stride = w as usize * 3;
    let dst_stride = nw as usize * 3;
    let mut out = RgbImage::new(nw, nh);
    let dst = out.as_mut();
    for y in 0..nh as usize {
        let dy = y as f32 - ncy;
        let row = &mut dst[y * dst_stride..(y + 1) * dst_stride];
        for x in 0..nw as usize {
            let dx = x as f32 - ncx;
            let sx = dx * c + dy * s + cx;
            let sy = -dx * s + dy * c + cy;
            let o = x * 3;
            if sx < 0.0 || sy < 0.0 || sx >= wf - 1.0 || sy >= hf - 1.0 {
                row[o] = 255;
                row[o + 1] = 255;
                row[o + 2] = 255;
                continue;
            }
            let x0 = sx as usize;
            let y0 = sy as usize;
            let fx = sx - x0 as f32;
            let fy = sy - y0 as f32;
            let i00 = y0 * stride + x0 * 3;
            let i10 = i00 + 3;
            let i01 = i00 + stride;
            let i11 = i01 + 3;
            // f32 быстрее целочисленной версии с u64-весами (замер: 17,5 против
            // 20,1 мс на кадре 1280x720 — docs/CONTEXT.md §0.10).
            let w00 = (1.0 - fx) * (1.0 - fy);
            let w10 = fx * (1.0 - fy);
            let w01 = (1.0 - fx) * fy;
            let w11 = fx * fy;
            for k in 0..3 {
                let v = src[i00 + k] as f32 * w00
                    + src[i10 + k] as f32 * w10
                    + src[i01 + k] as f32 * w01
                    + src[i11 + k] as f32 * w11;
                row[o + k] = v.clamp(0.0, 255.0) as u8;
            }
        }
    }
    DynamicImage::ImageRgb8(out)
}

/// Подготовка кадра: мелкий кадр увеличиваем, чтобы модель читала буквы.
fn prepare(img: &DynamicImage) -> DynamicImage {
    let rgb = img.to_rgb8();
    let (w, h) = rgb.dimensions();
    let short = w.min(h);
    if short == 0 || short >= MIN_SHORT_SIDE {
        return DynamicImage::ImageRgb8(rgb);
    }
    let k = (MIN_SHORT_SIDE as f32 / short as f32).min(3.0);
    let nw = ((w as f32 * k).round() as u32).max(1);
    let nh = ((h as f32 * k).round() as u32).max(1);
    let resized = image::imageops::resize(&rgb, nw, nh, image::imageops::FilterType::Lanczos3);
    DynamicImage::ImageRgb8(resized)
}

fn rotate_step(img: &DynamicImage, deg: u32) -> DynamicImage {
    match deg % 360 {
        90 => DynamicImage::ImageRgb8(image::imageops::rotate90(&img.to_rgb8())),
        180 => DynamicImage::ImageRgb8(image::imageops::rotate180(&img.to_rgb8())),
        270 => DynamicImage::ImageRgb8(image::imageops::rotate270(&img.to_rgb8())),
        _ => img.clone(),
    }
}

/// Поворот без копии при 0°: на кадре это экономит ~2 МБ аллокаций (A27).
fn rotate_step_cow(img: &DynamicImage, deg: u32) -> std::borrow::Cow<'_, DynamicImage> {
    match deg % 360 {
        0 => std::borrow::Cow::Borrowed(img),
        d => std::borrow::Cow::Owned(rotate_step(img, d)),
    }
}

fn lines_of(res: &[OcrResult]) -> Vec<LabelLine> {
    results_to_lines(res)
}

/// Одно чтение кадра: если текст наклонён, выравниваем и читаем заново,
/// оставляя результат лучше по числу найденных полей.
/// Число запусков детектора: нужно тесту, который доказывает, что на 180°
/// детекция не повторяется (docs/CONTEXT.md §0.14).
#[cfg(test)]
pub(crate) static DETECT_CALLS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

fn detect_polys(engine: &OcrOrt, img: &DynamicImage) -> Option<Vec<Polygon<f64>>> {
    #[cfg(test)]
    DETECT_CALLS.fetch_add(1, Ordering::Relaxed);
    let polys = engine.detect_polygons(img).ok()?;
    if polys.is_empty() {
        None
    } else {
        Some(polys)
    }
}

/// Зеркало рамок при повороте кадра на 180°: `(x, y) → (w − x, h − y)`. Рамки,
/// найденные на одной ориентации оси, годятся для второй без повторной детекции.
fn flip_polys_180(polys: &[Polygon<f64>], w: f64, h: f64) -> Vec<Polygon<f64>> {
    polys
        .iter()
        .map(|poly| {
            let coords: Vec<Coord<f64>> = poly
                .exterior()
                .coords()
                .map(|c| Coord { x: w - c.x, y: h - c.y })
                .collect();
            Polygon::new(LineString::from(coords), vec![])
        })
        .collect()
}

/// Рамки для ориентации `r`, если для этой же оси детекция уже была: они только
/// зеркалятся, детектор второй раз не запускается (docs/CONTEXT.md §0.14).
fn reused_polys(
    detected: &[(u32, Vec<Polygon<f64>>)],
    r: u32,
    w: f64,
    h: f64,
) -> Option<Vec<Polygon<f64>>> {
    detected
        .iter()
        .find(|(dr, _)| dr % 180 == r % 180)
        .map(|(_, p)| flip_polys_180(p, w, h))
}

fn attempt(engine: &OcrOrt, img: &DynamicImage) -> Option<(u32, LabelParse)> {
    let polys = detect_polys(engine, img)?;
    read_polys(engine, img, polys)
}

/// Распознавание по готовым рамкам: детекция уже сделана (или рамки зеркалены
/// с другой ориентации той же оси).
fn read_polys(
    engine: &OcrOrt,
    img: &DynamicImage,
    polys: Vec<Polygon<f64>>,
) -> Option<(u32, LabelParse)> {
    let res = engine.recognize_polygons(img, polys.clone()).ok()?;
    let angle = baseline_angle(&res);
    let mut best = {
        let parsed = parse_label(&lines_of(&res));
        (parse_score(&parsed), parsed)
    };
    // Полный набор уже прочитан — второй проход по наклону не нужен.
    if best.0 < FULL_SCORE && angle.abs() >= MIN_DESKEW_DEG && angle.abs() <= MAX_DESKEW_DEG {
        // Выпрямляем кропы слов, а не кадр: поворот кадра 1280x720 стоит 17,5-19,7 мс
        // (§0.10), поворот кропов слова — доли миллисекунды (§0.11). Рамки остаются
        // в системе координат исходного кадра, переносить их больше не нужно.
        if let Ok(res2) = engine.recognize_polygons_deskewed(img, polys.clone(), angle) {
            let p2 = parse_label(&lines_of(&res2));
            let s2 = parse_score(&p2);
            if s2 > best.0 {
                best = (s2, p2);
            }
        }
    }
    if best.0 == 0 {
        None
    } else {
        Some(best)
    }
}

/// Грубая оценка наклона строк по профилю проекции — без OCR-детекции.
/// Нужна, когда детектор не нашёл ни одного слова (сильный наклон, смаз):
/// тёмные пиксели проецируются на ось, перпендикулярную строкам, и берётся
/// угол с самым «пиковым» профилем. Работает на уменьшенной копии кадра.
fn estimate_skew_deg(img: &DynamicImage) -> Option<f64> {
    const WIDTH: u32 = 320;
    const BIN: f32 = 2.0;
    const MIN_DARK: usize = 64;
    let owned;
    let rgb = match img.as_rgb8() {
        Some(r) => r,
        None => {
            owned = img.to_rgb8();
            &owned
        }
    };
    let (w0, h0) = rgb.dimensions();
    if w0 == 0 || h0 == 0 {
        return None;
    }
    // Блочное усреднение сразу в яркость (§0.12): промежуточный уменьшенный кадр и
    // отдельный проход по нему стоили 9,57 мс на кадре 1280x720.
    let k = ((w0 as f32 / WIDTH as f32).ceil() as u32).max(1);
    let (w, h) = ((w0 / k).max(1), (h0 / k).max(1));
    // Яркость блоков в u8: 57 600 байт вместо 230 400 (f32). Precision не нужна —
    // порог тёмного блока 12 градаций, а внутри цикла счёта только целые.
    let mut luma = vec![0u8; (w * h) as usize];
    let mut total = 0u64;
    for oy in 0..h {
        let y1 = ((oy + 1) * k).min(h0);
        for ox in 0..w {
            let x1 = ((ox + 1) * k).min(w0);
            let (mut acc, mut n) = (0u32, 0u32);
            for y in oy * k..y1 {
                for x in ox * k..x1 {
                    let p = rgb.get_pixel(x, y);
                    // Целочисленная яркость (0,299/0,587/0,114 в 1/256) — без f32 в цикле.
                    acc += (u32::from(p[0]) * 77 + u32::from(p[1]) * 150 + u32::from(p[2]) * 29) >> 8;
                    n += 1;
                }
            }
            let v = if n > 0 { (acc / n) as u8 } else { 0 };
            luma[(oy * w + ox) as usize] = v;
            total += u64::from(v);
        }
    }
    let mean = total as f32 / luma.len().max(1) as f32;
    // Координаты блоков в u16: 4 байта на точку вместо 8, при 57 600 блоках это
    // 230 КБ вместо 460 КБ пика (замер — `frame_ops_are_cheap`).
    // Точки не накапливаем целиком: считаем их, затем берём каждую `stride`-ю
    // сразу в компактный u32 (x<<16|y). Пик — 16 КБ вместо сотен КБ (этап A, A28).
    let threshold = mean - 12.0;
    let dark_count = luma
        .iter()
        .filter(|v| f32::from(**v) < threshold)
        .count();
    if dark_count < MIN_DARK {
        return None;
    }
    let stride = (dark_count / 4000).max(1);
    let mut dark: Vec<u32> = Vec::with_capacity((dark_count / stride).min(4000) + 1);
    let mut seen = 0usize;
    for y in 0..h {
        for x in 0..w {
            if f32::from(luma[(y * w + x) as usize]) < threshold {
                if seen % stride == 0 {
                    dark.push((u32::from(x) << 16) | u32::from(y));
                }
                seen += 1;
            }
        }
    }
    let max_t = h as f32 + w as f32;
    let bins = ((max_t / BIN) as usize).max(2);
    let mut best = (0.0f64, f64::MIN);
    let mut hist = vec![0f32; bins];
    let mut deg = -45i32;
    while deg <= 45 {
        let a = (deg as f64).to_radians();
        let (s, c) = (a.sin() as f32, a.cos() as f32);
        for v in hist.iter_mut() {
            *v = 0.0;
        }
        for &p in &dark {
            let (x, y) = ((p >> 16) as f32, (p & 0xffff) as f32);
            // Инвариант вдоль строки с наклоном θ (y вниз): y·cosθ − x·sinθ.
            let t = -x * s + y * c + (w as f32 * 0.5);
            let i = (t / BIN) as usize;
            if i < bins {
                hist[i] += 1.0;
            }
        }
        // Пиковый профиль = высокая дисперсия по полосам.
        let n = hist.iter().filter(|v| **v > 0.0).count().max(1) as f32;
        let m = hist.iter().sum::<f32>() / n;
        let var = hist.iter().map(|v| (v - m) * (v - m)).sum::<f32>() / n;
        if (var as f64) > best.1 {
            best = (deg as f64, var as f64);
        }
        deg += 3;
    }
    if best.1 <= 0.0 {
        None
    } else {
        Some(best.0)
    }
}

/// Кэш ориентации превью обновляет только камера: снимок из галереи не должен
/// разворачивать превью камеры, у неё своя ориентация.
fn remembers_rotation(source: &ScanSource) -> bool {
    matches!(source, ScanSource::Camera)
}

fn read_label_for(
    engine: &OcrOrt,
    img: &DynamicImage,
    source: ScanSource,
) -> Result<LabelParse, String> {
    let from_camera = matches!(source, ScanSource::Camera);
    let local = read_label_inner(engine, img, remembers_rotation(&source), from_camera);
    // Облачный фолбэк (PLAN §4): только когда локально разобрано мало полей.
    // Для камеры облако здесь не зовётся: авто-облако кадров камеры живёт в
    // `ScannerHub::on_ocr_frame`, чтобы локальный OCR не ждал ответа сети.
    let local_score = local.as_ref().map(parse_score).unwrap_or(0);
    if local_score >= FULL_SCORE || from_camera {
        crate::cloud_ocr::mark_cloud(false);
        return local;
    }
    match crate::cloud_ocr::try_recognize(img) {
        Some(cloud) if parse_score(&cloud) > local_score => {
            crate::cloud_ocr::mark_cloud(true);
            Ok(cloud)
        }
        _ => {
            crate::cloud_ocr::mark_cloud(false);
            local
        }
    }
}

/// Дешёвая (без модели) оценка пригодности кадра: тёмно, пересвет, нет контраста,
/// смаз. Нужна, чтобы не гонять ONNX на кадрах, где текста заведомо не прочитать.
/// Возвращает подсказку оператору либо `None`, если кадр стоит распознавать.
pub fn frame_hint(img: &DynamicImage) -> Option<&'static str> {
    const WIDTH: u32 = 200;
    const MIN_CONTRAST: f32 = 6.0;
    const MIN_SHARPNESS: f32 = 8.0;
    const MIN_MEAN: f32 = 12.0;
    const MAX_MEAN: f32 = 248.0;

    let (w0, h0) = (img.width(), img.height());
    if w0 == 0 || h0 == 0 {
        return Some("Кадр пустой");
    }
    let k = (WIDTH as f32 / w0 as f32).min(1.0);
    let (w, h) = (
        ((w0 as f32 * k).round() as u32).max(1),
        ((h0 as f32 * k).round() as u32).max(1),
    );
    let gray: GrayImage = if (w, h) == (w0, h0) {
        img.to_luma8()
    } else {
        img.resize_exact(w, h, FilterType::Triangle).to_luma8()
    };
    let (w, h) = gray.dimensions();
    if w < 3 || h < 3 {
        return Some("Кадр слишком мал");
    }

    // Счёт целочисленный и по сырым строкам, без проверок границ на каждый пиксель
    // (этап A, A5): те же суммы, вчетверо дешевле.
    let raw = gray.as_raw();
    let stride = w as usize;
    let (mut sum, mut sum_sq) = (0u64, 0u64);
    let (mut lap_sum, mut lap_sq) = (0i64, 0u64);
    let mut lap_n = 0u64;
    for y in 1..h as usize - 1 {
        let row = &raw[y * stride..(y + 1) * stride];
        let up = &raw[(y - 1) * stride..y * stride];
        let down = &raw[(y + 1) * stride..(y + 2) * stride];
        for x in 1..stride - 1 {
            let c = u64::from(row[x]);
            sum += c;
            sum_sq += c * c;
            let lap = 4 * i64::from(row[x])
                - i64::from(up[x])
                - i64::from(down[x])
                - i64::from(row[x - 1])
                - i64::from(row[x + 1]);
            lap_sum += lap;
            lap_sq += (lap * lap) as u64;
            lap_n += 1;
        }
    }
    if lap_n == 0 {
        return None;
    }
    let n = lap_n as f64;
    let mean = sum as f64 / n;
    let contrast = (sum_sq as f64 / n - mean * mean).max(0.0).sqrt();
    let lap_mean = lap_sum as f64 / n;
    let sharpness = (lap_sq as f64 / n - lap_mean * lap_mean).max(0.0);

    if mean < f64::from(MIN_MEAN) {
        Some("Слишком темно — включите свет")
    } else if mean > f64::from(MAX_MEAN) {
        Some("Пересвет — уберите блик")
    } else if contrast < f64::from(MIN_CONTRAST) {
        Some("Мало контраста — наведите на этикетку")
    } else if sharpness < f64::from(MIN_SHARPNESS) {
        Some("Кадр смазан — держите телефон ровно")
    } else {
        None
    }
}

/// `remember_rot` = false для фото из галереи: их поворот не должен разворачивать
/// превью камеры (у камеры своя ориентация, она выбирается по кадрам камеры).
pub(crate) fn read_label_inner(
    engine: &OcrOrt,
    img: &DynamicImage,
    remember_rot: bool,
    precheck: bool,
) -> Result<LabelParse, String> {
    // Кадр камеры проверяем до запуска модели: это экономит заряд на слабых телефонах.
    if precheck {
        if let Some(hint) = frame_hint(img) {
            return Err(hint.to_string());
        }
    }
    let cached = preferred_rotation();
    let base = prepare(img);
    // Ось строк оцениваем один раз и дёшево: чаще всего это убирает два лишних
    // прогона модели из четырёх (docs/CONTEXT.md §0.7).
    let horizontal = rows_are_horizontal(&base);
    let mut best: Option<(u32, LabelParse, u32)> = None;
    let mut cached_score: Option<u32> = None;
    // Рамки запоминаем по оси: для 180° они зеркалятся, детектор второй раз не нужен.
    let mut detected: Vec<(u32, Vec<Polygon<f64>>)> = Vec::new();
    for r in ordered_rotations(cached, horizontal) {
        let cand_cow = rotate_step_cow(&base, r);
        let cand: &DynamicImage = cand_cow.as_ref();
        let reused = reused_polys(&detected, r, f64::from(cand.width()), f64::from(cand.height()));
        let outcome = match reused {
            Some(polys) => read_polys(engine, cand, polys),
            None => match detect_polys(engine, cand) {
                Some(polys) => {
                    let out = read_polys(engine, cand, polys.clone());
                    detected.push((r, polys));
                    out
                }
                None => None,
            },
        };
        if let Some((score, parsed)) = outcome {
            if r == cached {
                cached_score = Some(score);
            }
            let better = best.as_ref().map(|(s, _, _)| score > *s).unwrap_or(true);
            if better {
                best = Some((score, parsed, r));
            }
            // Полный набор полей — дальше крутить кадр незачем (экономия CPU на слабых телефонах).
            if best.as_ref().map(|(s, _, _)| *s >= FULL_SCORE).unwrap_or(false) {
                break;
            }
        }
    }
    // Детектор не нашёл ни слова ни в одной ориентации: вероятно, строки сильно
    // наклонены. Оцениваем наклон по профилю проекции и пробуем ещё раз.
    if best.is_none() {
        let now = now_ms();
        let fails = SKEW_FAILS.load(Ordering::Relaxed);
        if skew_retry_due(now, LAST_SKEW_TRY_MS.load(Ordering::Relaxed), fails) {
            LAST_SKEW_TRY_MS.store(now, Ordering::Relaxed);
            for r in ordered_rotations(0, horizontal) {
                let cand = rotate_step(&base, r);
                let Some(skew) = estimate_skew_deg(&cand) else {
                    continue;
                };
                if skew.abs() < MIN_DESKEW_DEG {
                    continue;
                }
                let straight = rotate_arbitrary(&cand, -skew);
                if let Some((score, parsed)) = attempt(engine, &straight) {
                    if best.as_ref().map(|(s, _, _)| score > *s).unwrap_or(true) {
                        best = Some((score, parsed, r));
                    }
                }
                if best.as_ref().map(|(s, _, _)| *s >= FULL_SCORE).unwrap_or(false) {
                    break;
                }
            }
        }
    }
    match best {
        Some((score, parsed, rot)) => {
            if remember_rot && should_switch_rotation(rot, cached, score, cached_score) {
                PREFERRED_ROT.store(rot, Ordering::Relaxed);
            }
            SKEW_FAILS.store(0, Ordering::Relaxed);
            Ok(parsed)
        }
        None => {
            let fails = SKEW_FAILS.load(Ordering::Relaxed);
            SKEW_FAILS.store(fails.saturating_add(1).min(8), Ordering::Relaxed);
            Err("На кадре не найден текст этикетки".to_string())
        }
    }
}

/// Менять ориентацию превью только при явном выигрыше: иначе на шумных кадрах
/// картинка «прыгает» между равными вариантами (0° ↔ 90°).
fn should_switch_rotation(
    chosen: u32,
    cached: u32,
    chosen_score: u32,
    cached_score: Option<u32>,
) -> bool {
    chosen == cached
        || chosen_score >= FULL_SCORE
        || cached_score.map(|cs| chosen_score > cs + 1).unwrap_or(true)
}

fn process_camera(engine: &OcrOrt, rgb: Vec<u8>, width: u32, height: u32) -> ScanUpdate {
    let start = Instant::now();
    let result = (|| -> Result<(LabelParse, image::GrayImage), String> {
        let img = RgbImage::from_raw(width, height, rgb)
            .ok_or_else(|| "Буфер кадра неверного размера".to_string())?;
        let dynimg = DynamicImage::ImageRgb8(img);
        let parsed = read_label_for(engine, &dynimg, ScanSource::Camera)?;
        let crop = crate::dataset::label_crop(&dynimg);
        Ok((parsed, crop))
    })();
    let (fields, crop, error) = match result {
        Ok((parsed, crop)) => (parsed, Some(crop), None),
        Err(e) => (LabelParse::default(), None, Some(e)),
    };
    ScanUpdate {
        source: ScanSource::Camera,
        fields,
        preview: None,
        error,
        elapsed_ms: start.elapsed().as_millis(),
        cloud: crate::cloud_ocr::last_was_cloud(),
        slow: false,
        crop,
    }
}

fn open_oriented(path: &PathBuf) -> Result<DynamicImage, String> {
    use image::{ImageDecoder, ImageReader};
    let reader = ImageReader::open(path)
        .map_err(|e| format!("Не удалось открыть фото: {e}"))?
        .with_guessed_format()
        .map_err(|e| format!("Не удалось определить формат: {e}"))?;
    let mut decoder = reader
        .into_decoder()
        .map_err(|e| format!("Не удалось декодировать фото: {e}"))?;
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(decoder)
        .map_err(|e| format!("Не удалось декодировать фото: {e}"))?;
    img.apply_orientation(orientation);
    Ok(img)
}

pub fn load_photo_rgb(path: &PathBuf) -> Result<(Vec<u8>, u32, u32), String> {
    let img = open_oriented(path)?;
    let rgb = img.to_rgb8();
    let (w, h) = rgb.dimensions();
    let max_side = 1600u32;
    let scale = (max_side as f32 / w.max(h) as f32).min(1.0);
    if scale < 1.0 {
        let nw = ((w as f32 * scale).round() as u32).max(1);
        let nh = ((h as f32 * scale).round() as u32).max(1);
        let resized = image::imageops::resize(&rgb, nw, nh, image::imageops::FilterType::Triangle);
        Ok((resized.into_raw(), nw, nh))
    } else {
        Ok((rgb.into_raw(), w, h))
    }
}

fn photo_preview(path: &PathBuf) -> Option<RgbaFrame> {
    let img = open_oriented(path).ok()?;
    let max_side = 900u32;
    let (w, h) = (img.width(), img.height());
    let scale = (max_side as f32 / w.max(h) as f32).min(1.0);
    let (nw, nh) = if scale < 1.0 {
        (((w as f32 * scale).round() as u32).max(1), ((h as f32 * scale).round() as u32).max(1))
    } else {
        (w, h)
    };
    let rgba = if scale < 1.0 {
        let small = img.resize_exact(nw, nh, image::imageops::FilterType::Triangle);
        small.to_rgba8()
    } else {
        img.to_rgba8()
    };
    Some(RgbaFrame { pixels: rgba.into_raw(), width: nw, height: nh })
}

fn process_photo(engine: &OcrOrt, path: &PathBuf) -> ScanUpdate {
    let start = Instant::now();
    let preview = photo_preview(path);
    let result = (|| -> Result<(LabelParse, image::GrayImage), String> {
        let (rgb, w, h) = load_photo_rgb(path)?;
        let img = RgbImage::from_raw(w, h, rgb)
            .ok_or_else(|| "Буфер фото неверного размера".to_string())?;
        let dynimg = DynamicImage::ImageRgb8(img);
        let parsed = read_label_for(engine, &dynimg, ScanSource::Photo)?;
        let crop = crate::dataset::label_crop(&dynimg);
        Ok((parsed, crop))
    })();
    let (fields, crop, error) = match result {
        Ok((parsed, crop)) => (parsed, Some(crop), None),
        Err(e) => (LabelParse::default(), None, Some(e)),
    };
    ScanUpdate {
        cloud: crate::cloud_ocr::last_was_cloud(),
        slow: false,
        source: ScanSource::Photo,
        fields,
        preview,
        error,
        elapsed_ms: start.elapsed().as_millis(),
        crop,
    }
}

/// Запустить фоновый поток OCR. Движок создаётся лениво при первом кадре.
/// Быстрый хэш кадра: выборка каждого 37-го байта. Нужен только для ответа
/// «кадр не изменился», точности не требует (этап A, A11).
fn frame_hash(rgb: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in rgb.iter().step_by(37) {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    h
}

/// Состояние воркера OCR: движок, ошибка сборки и кэш последнего удачного кадра.
/// Освобождение одно на все пути (`release`): и явный `Release`, и простой 12 с дают
/// ровно одно и то же состояние. Иначе после простоя движок уже выгружен, а кэш кадра
/// жив — первая отдача шла бы из кэша (нашёл QA, M-2).
struct EngineSlot {
    engine: Option<OcrOrt>,
    engine_err: Option<String>,
    last_ok_hash: Option<u64>,
    last_ok: Option<ScanUpdate>,
}

impl EngineSlot {
    fn new() -> Self {
        Self {
            engine: None,
            engine_err: None,
            last_ok_hash: None,
            last_ok: None,
        }
    }

    fn release(&mut self) {
        *self = Self::new();
    }

    fn needs_build(&self) -> bool {
        self.engine.is_none() && self.engine_err.is_none()
    }

    /// Ответ на этот же кадр из кэша (A11). Хэш пишется только для успешного кадра,
    /// поэтому чужой результат после неудачного кадра не отдаётся (C1).
    fn cached(&self, hash: u64) -> Option<ScanUpdate> {
        if self.last_ok_hash == Some(hash) {
            self.last_ok.as_ref().map(|prev| {
                let mut cached = prev.clone();
                cached.elapsed_ms = 0;
                cached
            })
        } else {
            None
        }
    }

    /// Кэш пишется только для удачного кадра: иначе следующий такой же кадр получил бы
    /// результат предыдущего, чужого (правило C1 из раунда 2).
    fn remember_if_ok(&mut self, hash: u64, update: &ScanUpdate) {
        if update.error.is_none() {
            self.last_ok_hash = Some(hash);
            self.last_ok = Some(update.clone());
        }
    }
}

pub fn spawn_ocr_worker<F>(on_update: F) -> OcrHandle
where
    F: Fn(ScanUpdate) + Send + 'static,
{
    let (tx, rx): (Sender<OcrJob>, Receiver<OcrJob>) = mpsc::channel();
    std::thread::Builder::new()
        .name("ng-ocr".to_string())
        .spawn(move || {
            let mut slot = EngineSlot::new();
            // Watchdog: после кадра дольше 6 с камерные кадры пропускаются 5 с (A32).
            let mut slow_until: Option<Instant> = None;
            // Простой дольше 12 с освобождает движок: так он уходит и при уходе
            // со сканера, и в фоне, и при погашенном экране (A14/A30).
            const IDLE_RELEASE: std::time::Duration = std::time::Duration::from_secs(12);
            loop {
                let mut job = match rx.recv_timeout(IDLE_RELEASE) {
                    Ok(job) => job,
                    Err(RecvTimeoutError::Timeout) => {
                        slot.release();
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                };
                // Забираем только самый свежий кадр, чтобы не копить очередь.
                while let Ok(next) = rx.try_recv() {
                    if matches!(next, OcrJob::WarmUp) && !matches!(job, OcrJob::WarmUp) {
                        continue;
                    }
                    job = next;
                }
                // Release до сборки движка: иначе движок строился бы только для того,
                // чтобы сразу упасть в ветке Release (QA N-1).
                if matches!(job, OcrJob::Release) {
                    slot.release();
                    continue;
                }
                if slot.needs_build() {
                    match build_engine() {
                        Ok(e) => {
                            // Сессия ORT и первый прогон — до первого кадра (A14).
                            e.warm_up();
                            slot.engine = Some(e);
                        }
                        Err(e) => slot.engine_err = Some(e),
                    }
                }
                let Some(eng) = slot.engine.as_ref() else {
                    let source = match job {
                        OcrJob::Camera { .. } => ScanSource::Camera,
                        OcrJob::Photo { .. } => ScanSource::Photo,
                        OcrJob::WarmUp | OcrJob::Release => continue,
                    };
                    on_update(ScanUpdate {
                        source,
                        fields: LabelParse::default(),
                        preview: None,
                        error: slot.engine_err.clone(),
                        elapsed_ms: 0,
                        cloud: false,
                        slow: false,
                        crop: None,
                    });
                    continue;
                };
                let mut update = match job {
                    OcrJob::WarmUp => continue,
                    // До этой ветки Release не доходит: он обрабатывается сразу после
                    // получения задания, без сборки движка (QA N-1).
                    OcrJob::Release => continue,
                    OcrJob::Camera { rgb, width, height } => {
                        if slow_until.map(|t| Instant::now() < t).unwrap_or(false) {
                            continue;
                        }
                        let hash = frame_hash(&rgb);
                        if let Some(cached) = slot.cached(hash) {
                            on_update(cached);
                            continue;
                        }
                        let u = process_camera(eng, rgb, width, height);
                        slot.remember_if_ok(hash, &u);
                        u
                    }
                    OcrJob::Photo { path } => {
                        slot.last_ok_hash = None;
                        process_photo(eng, &path)
                    }
                };
                if update.elapsed_ms > 6_000 {
                    slow_until = Some(Instant::now() + std::time::Duration::from_secs(5));
                    update.slow = true;
                }
                on_update(update);
            }
        })
        .expect("spawn OCR worker");
    OcrHandle {
        tx,
        released: Arc::new(AtomicBool::new(false)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slot_update(elapsed_ms: u128) -> ScanUpdate {
        ScanUpdate {
            source: ScanSource::Camera,
            fields: LabelParse::default(),
            preview: None,
            error: None,
            elapsed_ms,
            cloud: false,
            slow: false,
            crop: None,
        }
    }

    #[test]
    fn zero_degrees_does_not_copy_frame() {
        let img = DynamicImage::ImageRgb8(image::RgbImage::from_pixel(40, 20, image::Rgb([9, 8, 7])));
        let cow = rotate_step_cow(&img, 0);
        assert!(matches!(cow, std::borrow::Cow::Borrowed(_)), "0° обязан обойтись без копии");
        let cow = rotate_step_cow(&img, 90);
        assert!(matches!(cow, std::borrow::Cow::Owned(_)), "90° требует поворота");
        assert_eq!((cow.width(), cow.height()), (20, 40), "размеры после поворота");
    }

    #[test]
    fn release_clears_engine_and_frame_cache() {
        let mut slot = EngineSlot::new();
        slot.engine_err = Some("нет библиотеки".to_string());
        slot.remember_if_ok(42, &slot_update(7));
        assert_eq!(slot.cached(42).map(|u| u.elapsed_ms), Some(0));

        // Простой 12 с и явный Release идут одним путём (M-2): кэш не переживает движок.
        slot.release();
        assert!(slot.cached(42).is_none());
        assert!(slot.engine_err.is_none());
        assert!(slot.needs_build());
    }

    #[test]
    fn cache_hit_only_for_same_hash() {
        let mut slot = EngineSlot::new();
        slot.remember_if_ok(7, &slot_update(9));
        assert!(slot.cached(8).is_none());
        assert_eq!(slot.cached(7).map(|u| u.elapsed_ms), Some(0));
    }

    #[test]
    fn failed_frame_does_not_overwrite_cache() {
        let mut slot = EngineSlot::new();
        let ok = slot_update(9);
        slot.remember_if_ok(7, &ok);
        assert_eq!(slot.cached(7).map(|u| u.elapsed_ms), Some(0));

        // Кадр 8 пришёл с ошибкой: кэш остаётся от кадра 7 (C1), иначе кадр 8 отдал бы
        // чужой результат, а кадр 7 перестал бы попадать в кэш.
        let mut failed = slot_update(4);
        failed.error = Some("На кадре не найден текст".to_string());
        slot.remember_if_ok(8, &failed);
        assert!(slot.cached(8).is_none(), "неудачный кадр не попадает в кэш");
        assert_eq!(slot.cached(7).map(|u| u.elapsed_ms), Some(0));
        assert!(slot.cached(7).map(|u| u.error.is_none()).unwrap_or(false));
    }

    fn boxed_result(pts: Vec<(f64, f64)>, text: &str) -> OcrResult {
        use geo_types::{Point, Polygon};
        let ring: Vec<Point<f64>> = pts
            .iter()
            .chain(pts.first())
            .map(|(x, y)| Point::new(*x, *y))
            .collect();
        OcrResult {
            text: text.to_string(),
            confidence: 0.99,
            bounding_box: Polygon::new(ring.into(), vec![]),
        }
    }

    #[test]
    fn frame_hash_detects_changed_frame() {
        // A11: кэш кадра отвечает «тот же кадр» только при совпадении содержимого.
        let a = vec![10u8; 720 * 1280 / 4];
        let mut b = a.clone();
        assert_eq!(frame_hash(&a), frame_hash(&b));
        b[37 * 10] = 11;
        assert_ne!(frame_hash(&a), frame_hash(&b));
    }

    #[test]
    fn baseline_angle_detects_slope() {
        fn boxed(cx: f64, cy: f64, deg: f64) -> OcrResult {
            let a = deg.to_radians();
            let (c, s) = (a.cos(), a.sin());
            let pts: Vec<(f64, f64)> = [(-40.0, -10.0), (40.0, -10.0), (40.0, 10.0), (-40.0, 10.0)]
                .iter()
                .map(|(x, y)| (cx + x * c - y * s, cy + x * s + y * c))
                .collect();
            boxed_result(pts, "Футер")
        }
        let res = vec![boxed(100.0, 100.0, 12.0), boxed(100.0, 140.0, 12.0)];
        let a = baseline_angle(&res);
        assert!((a - 12.0).abs() < 0.5, "угол {a}");
        let flat = vec![boxed(100.0, 100.0, 0.0)];
        assert!(baseline_angle(&flat).abs() < 0.5);
    }

    use image::{ImageBuffer, Rgb};

    fn banded_label(rotate: u32) -> DynamicImage {
        let mut img = ImageBuffer::from_pixel(640, 360, Rgb([255u8, 255, 255]));
        for line in 0..5u32 {
            let y = 40 + line * 60;
            for x in 60..560u32 {
                for dy in 0..18u32 {
                    img.put_pixel(x, y + dy, Rgb([15u8, 15, 15]));
                }
            }
        }
        let img = DynamicImage::ImageRgb8(img);
        match rotate % 360 {
            90 => DynamicImage::ImageRgb8(image::imageops::rotate90(&img.to_rgb8())),
            180 => DynamicImage::ImageRgb8(image::imageops::rotate180(&img.to_rgb8())),
            270 => DynamicImage::ImageRgb8(image::imageops::rotate270(&img.to_rgb8())),
            _ => img,
        }
    }

    #[test]
    fn rows_are_horizontal_follows_text_lines() {
        assert_eq!(rows_are_horizontal(&banded_label(0)), Some(true));
        assert_eq!(rows_are_horizontal(&banded_label(180)), Some(true));
        assert_eq!(rows_are_horizontal(&banded_label(90)), Some(false));
        assert_eq!(rows_are_horizontal(&banded_label(270)), Some(false));
        // Ровное поле без текста: признаков нет, порядок остаётся полным.
        let blank = DynamicImage::ImageRgb8(ImageBuffer::from_pixel(320, 240, Rgb([255u8, 255, 255])));
        assert_eq!(rows_are_horizontal(&blank), None);
    }

    #[test]
    fn ordered_rotations_puts_hinted_axis_first() {
        for cached in [0u32, 90, 180, 270] {
            for horizontal in [Some(true), Some(false), None] {
                let order = ordered_rotations(cached, horizontal);
                let mut sorted = order;
                sorted.sort_unstable();
                assert_eq!(sorted, [0, 90, 180, 270], "круг сохранён: {order:?}");
                match horizontal {
                    Some(true) => assert!(order[..2].iter().all(|d| d % 180 == 0), "{order:?}"),
                    Some(false) => assert!(order[..2].iter().all(|d| d % 180 != 0), "{order:?}"),
                    None => assert_eq!(order[0], cached % 360),
                }
            }
        }
    }

    /// Стоимость подсказки оси: числа идут в docs/CONTEXT.md §0.7.
    #[test]
    fn projection_hint_is_cheap() {
        let img = banded_label(0).to_rgb8();
        let full = DynamicImage::ImageRgb8(image::imageops::resize(
            &img,
            1280,
            720,
            FilterType::Triangle,
        ));
        let start = Instant::now();
        let mut seen = 0u32;
        for _ in 0..20 {
            if rows_are_horizontal(&full).is_some() {
                seen += 1;
            }
        }
        let per_call = start.elapsed().as_secs_f64() * 1000.0 / 20.0;
        eprintln!("подсказка оси: {per_call:.2} мс на кадр 1280x720 ({seen} из 20)");
        assert_eq!(seen, 20);
        // Секунды только печатаются: на 2-ядерном раннере они плавают (QA раунды
        // 12–14). Свойство «подсказка срабатывает на наклонных строках» держит
        // `assert_eq!(seen, 20)` выше, стоимость снимается в release (§0.7).
    }

    #[test]
    fn rotation_order_covers_full_circle() {
        for cached in [0, 90, 180, 270, 360, 45, 7] {
            let order = rotation_order(cached);
            let mut sorted = order;
            sorted.sort_unstable();
            assert_eq!(sorted, [0, 90, 180, 270], "круг ориентаций для {cached}: {order:?}");
            if matches!(cached % 360, 90 | 180 | 270) {
                assert_eq!(order[0], cached % 360, "рабочий поворот пробуем первым: {order:?}");
            } else {
                assert_eq!(order[0], 0, "неизвестный кэш не должен ломать порядок: {order:?}");
            }
        }
    }

    #[test]
    fn parse_score_prefers_full_set() {
        let empty = LabelParse::default();
        let partial = LabelParse { name: "Футер".into(), ..Default::default() };
        let full = LabelParse {
            name: "Футер".into(),
            color: "синий".into(),
            meters: Some(50.0),
            raw: Vec::new(),
        };
        assert_eq!(parse_score(&empty), 0);
        assert!(parse_score(&partial) > parse_score(&empty));
        assert!(parse_score(&full) > parse_score(&partial));
    }

    #[test]
    fn skew_estimate_finds_line_tilt() {
        use image::{Rgb, RgbImage};
        fn stripes(deg: f64) -> DynamicImage {
            let mut img = RgbImage::from_pixel(240, 240, Rgb([255, 255, 255]));
            for i in 0..6u32 {
                let y0 = 30 + i * 30;
                for y in y0..(y0 + 7) {
                    for x in 10..230 {
                        img.put_pixel(x, y, Rgb([0, 0, 0]));
                    }
                }
            }
            let src = DynamicImage::ImageRgb8(img);
            if deg == 0.0 {
                src
            } else {
                rotate_arbitrary(&src, deg)
            }
        }
        let flat = estimate_skew_deg(&stripes(0.0)).expect("ровные строки видны");
        assert!(flat.abs() <= 3.0, "ровные строки дали наклон {flat}°");
        for deg in [12.0, -18.0, 30.0] {
            let est = estimate_skew_deg(&stripes(deg)).expect("наклонённые строки видны");
            assert!(
                (est - deg).abs() <= 5.0,
                "наклон {deg}° оценён как {est}° (знак и величина важны)"
            );
        }
    }

    #[test]
    fn skew_retry_is_rate_limited() {
        assert!(skew_retry_due(1_000, 0, 0), "первый раз пробуем сразу");
        assert!(!skew_retry_due(1_000 + SKEW_RETRY_MS - 1, 1_000, 0), "слишком часто");
        assert!(skew_retry_due(1_000 + SKEW_RETRY_MS, 1_000, 0), "через 1.5 с снова можно");
        assert!(!skew_retry_due(900, 1_000, 0), "время назад не должно ломать проверку");
    }

    #[test]
    fn skew_retry_backs_off_after_failures() {
        assert_eq!(skew_retry_delay_ms(0), SKEW_RETRY_MS);
        assert_eq!(skew_retry_delay_ms(1), 2 * SKEW_RETRY_MS);
        assert_eq!(skew_retry_delay_ms(2), 4 * SKEW_RETRY_MS);
        assert_eq!(skew_retry_delay_ms(9), SKEW_MAX_RETRY_MS, "пауза не растёт бесконечно");
        assert!(!skew_retry_due(1_000 + SKEW_RETRY_MS, 1_000, 2), "после неудач ждём дольше");
        assert!(skew_retry_due(1_000 + 4 * SKEW_RETRY_MS, 1_000, 2));
    }

    #[test]
    fn rotation_cache_is_updated_by_camera_only() {
        assert!(remembers_rotation(&ScanSource::Camera));
        assert!(!remembers_rotation(&ScanSource::Photo));
    }

    /// Страховка от перепутанных аргументов на месте вызова: процессоры обязаны
    /// передавать свой источник, иначе превью камеры перестаёт разворачиваться.
    #[test]
    fn processors_pass_their_own_source() {
        let src = include_str!("ocr.rs");
        let camera = src
            .split("fn process_camera")
            .nth(1)
            .and_then(|s| s.split("fn ").next())
            .unwrap_or("");
        let photo = src
            .split("fn process_photo")
            .nth(1)
            .and_then(|s| s.split("fn ").next())
            .unwrap_or("");
        assert!(
            camera.contains("read_label_for(engine, &dynimg, ScanSource::Camera)"),
            "камера должна обновлять кэш ориентации"
        );
        assert!(
            photo.contains("read_label_for(engine, &dynimg, ScanSource::Photo)"),
            "фото из галереи не должно менять кэш ориентации камеры"
        );
    }

    #[test]
    fn rotation_switch_needs_margin() {
        assert!(should_switch_rotation(0, 0, 3, Some(3)), "тот же поворот — запись безвредна");
        assert!(should_switch_rotation(90, 0, 7, Some(6)), "полный набор — переключаемся");
        assert!(should_switch_rotation(90, 0, 6, None), "кэш ничего не дал — переключаемся");
        assert!(!should_switch_rotation(90, 0, 6, Some(6)), "равный счёт — не прыгаем");
        assert!(!should_switch_rotation(90, 0, 6, Some(5)), "выигрыш 1 — ждём уверенности");
        assert!(should_switch_rotation(90, 0, 6, Some(3)), "явный выигрыш — переключаемся");
    }

    #[test]
    fn skew_estimate_ignores_blank_frame() {
        use image::{Rgb, RgbImage};
        let blank = DynamicImage::ImageRgb8(RgbImage::from_pixel(120, 120, Rgb([255, 255, 255])));
        assert!(estimate_skew_deg(&blank).is_none(), "пустой кадр не даёт наклона");
    }

    /// Замер стоимости подготовки кадра: поворот с интерполяцией и оценка наклона
    /// на кадре 1280x720 — их платим на каждом выпрямлении (docs/CONTEXT.md §0.10).
    #[test]
    fn frame_ops_are_cheap() {
        let mut img = RgbImage::new(1280, 720);
        for (x, y, p) in img.enumerate_pixels_mut() {
            let v = ((x / 8 + y / 6) % 2) as u8 * 200 + 30;
            *p = image::Rgb([v, v, v]);
        }
        let base = DynamicImage::ImageRgb8(img);
        let mut rot = f64::MAX;
        let mut skew = f64::MAX;
        for i in 0..4 {
            let t0 = std::time::Instant::now();
            let out = rotate_arbitrary(&base, 7.0);
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            assert!(out.width() > 1280);
            if i > 0 {
                rot = rot.min(ms);
            }
            let t0 = std::time::Instant::now();
            let _ = estimate_skew_deg(&base);
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            if i > 0 {
                skew = skew.min(ms);
            }
        }
        eprintln!("кадр 1280x720: rotate_arbitrary {rot:.2} мс, estimate_skew_deg {skew:.2} мс");
        // Секунды остаются только в выводе: на 2-ядерном раннере они плавают и роняли
        // CI (QA раунды 12–13). Утверждение — про память: §0.12 обещает оценку наклона
        // без промежуточного кадра, и это видно детерминированно. Чистый прогон держит
        // 57,6 КБ яркости (`u8`) + до 230 КБ тёмных блоков (`u16`-пары) + история —
        // пик ниже 600 КБ; возврат `imageops::resize` (кадр 320×180×3 = 172,8 КБ плюс
        // буферы проходов) выводит пик за 1 МБ.
        crate::ocr::test_alloc::reset();
        let _ = estimate_skew_deg(&base);
        let peak = crate::ocr::test_alloc::peak();
        eprintln!("пик памяти estimate_skew_deg: {peak} байт");
        assert!(
            peak < 600_000,
            "оценка наклона выделяет {peak} байт — похоже, вернулся промежуточный кадр (§0.12)"
        );
    }

    /// A1: зеркало рамок и переиспользование детекции по оси (§0.14).
    #[test]
    fn flipped_polys_double_back_and_reuse_by_axis() {
        let poly = Polygon::new(
            LineString::from(vec![
                Coord { x: 10.0, y: 20.0 },
                Coord { x: 90.0, y: 20.0 },
                Coord { x: 90.0, y: 50.0 },
                Coord { x: 10.0, y: 50.0 },
                Coord { x: 10.0, y: 20.0 },
            ]),
            vec![],
        );
        let flipped = flip_polys_180(std::slice::from_ref(&poly), 100.0, 60.0);
        let back = flip_polys_180(&flipped, 100.0, 60.0);
        assert_eq!(back[0].exterior().0, poly.exterior().0, "двойное зеркало = исходное");
        let c = flipped[0].exterior().coords().next().unwrap();
        assert_eq!((c.x, c.y), (90.0, 40.0), "угол зеркалится по обеим осям");

        let detected = vec![(0u32, vec![poly.clone()])];
        assert!(reused_polys(&detected, 180, 100.0, 60.0).is_some(), "180° по той же оси");
        assert!(reused_polys(&detected, 90, 100.0, 60.0).is_none(), "другая ось — своя детекция");
    }

    /// A5.2: оценка наклона не должна строить уменьшенную копию кадра.
    #[test]
    fn skew_estimate_is_cheap() {
        use image::{Rgb, RgbImage};
        let mut img = RgbImage::new(1280, 720);
        for (x, y, p) in img.enumerate_pixels_mut() {
            let v = if (y / 12) % 2 == 0 { 20 } else { 230 };
            let _ = x;
            *p = Rgb([v, v, v]);
        }
        let base = DynamicImage::ImageRgb8(img);
        let _ = estimate_skew_deg(&base);
        let mut best = f64::MAX;
        for _ in 0..4 {
            let t0 = std::time::Instant::now();
            let _ = estimate_skew_deg(&base);
            best = best.min(t0.elapsed().as_secs_f64() * 1000.0);
        }
        eprintln!("оценка наклона 1280x720: {best:.2} мс");
        // Секунды только печатаются. Утверждение — про память: оценка обязана идти
        // одним проходом без промежуточного кадра (§0.12), это детерминировано.
        crate::ocr::test_alloc::reset();
        let _ = estimate_skew_deg(&base);
        let peak = crate::ocr::test_alloc::peak();
        eprintln!("пик памяти оценки наклона: {peak} байт");
        assert!(peak < 600_000, "оценка наклона выделяет {peak} байт (§0.12)");
    }

    /// A5.1: выпрямление кропов слов должно быть дешевле поворота кадра.
    #[test]
    fn deskew_pass_avoids_frame_rotation() {
        use image::{Rgb, RgbImage};
        use std::time::Instant;
        let (w, h) = (1280u32, 720u32);
        let mut rgb = RgbImage::from_pixel(w, h, Rgb([255, 255, 255]));
        for y in (40..700).step_by(36) {
            for x in 60..1200 {
                rgb.put_pixel(x, y, Rgb([30, 30, 30]));
                rgb.put_pixel(x, y + 1, Rgb([30, 30, 30]));
            }
        }
        let img = DynamicImage::ImageRgb8(rgb);
        let angle = 7.0f64;
        let src = img.as_rgb8().unwrap();
        // Реальный кадр этикетки: 40 слов примерно 160x40.
        let boxes: Vec<(u32, u32, u32, u32)> = (0..40)
            .map(|i| {
                let x = 60 + (i % 8) * 145;
                let y = 40 + (i / 8) * 130;
                (x, y, 160, 40)
            })
            .collect();
        let run_crops = || {
            let t0 = Instant::now();
            for &(x, y, bw, bh) in &boxes {
                let crop = image::imageops::crop_imm(src, x, y, bw, bh).to_image();
                let _ = rotate_arbitrary(&DynamicImage::ImageRgb8(crop), -angle);
            }
            t0.elapsed().as_secs_f64() * 1000.0
        };
        let run_frame = || {
            let t0 = Instant::now();
            let _ = rotate_arbitrary(&img, -angle);
            t0.elapsed().as_secs_f64() * 1000.0
        };
        let _ = run_crops();
        let _ = run_frame();
        let crops_ms = (0..3).map(|_| run_crops()).fold(f64::MAX, f64::min);
        let frame_ms = (0..3).map(|_| run_frame()).fold(f64::MAX, f64::min);
        eprintln!(
            "выпрямление: кадр 1280x720 {frame_ms:.2} мс, 40 кропов 160x40 {crops_ms:.2} мс (×{:.1})",
            frame_ms / crops_ms.max(0.01)
        );
        // Утверждение — про объём работы прод-функции, а не про секунды: время на
        // 2-ядерном раннере CI плывёт (наблюдалось ×1,2 при debug ×2,5 локально), а
        // число пикселей, реально повёрнутых `rotate_arbitrary`, детерминировано.
        // Если вместо кропов начнут поворачивать кадр, счётчик вырастет в 40 раз.
        let rotated_px = |f: &dyn Fn() -> f64| {
            ROTATED_PX.with(|c| c.set(0));
            let _ = f();
            ROTATED_PX.with(|c| c.get())
        };
        let crop_px = rotated_px(&run_crops);
        let frame_px = rotated_px(&run_frame);
        eprintln!("повёрнуто пикселей: кропы {crop_px}, кадр {frame_px} (×{:.1})", frame_px as f64 / crop_px.max(1) as f64);
        assert!(
            crop_px * 2 <= frame_px,
            "кропы обрабатывают не меньше половины кадра: {crop_px} против {frame_px}"
        );
    }

    #[test]
    fn rotate_arbitrary_keeps_size_and_content() {
        let mut img = RgbImage::new(40, 20);
        for (x, y, p) in img.enumerate_pixels_mut() {
            *p = if x < 20 { image::Rgb([0, 0, 0]) } else { image::Rgb([255, 255, 255]) };
            let _ = y;
        }
        let src = DynamicImage::ImageRgb8(img);
        let same = rotate_arbitrary(&src, 0.0);
        assert_eq!(same.to_rgb8().dimensions(), src.to_rgb8().dimensions());
        let turned = rotate_arbitrary(&src, 90.0);
        let (w, h) = turned.to_rgb8().dimensions();
        assert!(h > w, "после поворота на 90° кадр становится вертикальным: {w}x{h}");
    }

    #[test]
    fn geometry_aligns_rotated_boxes() {
        use geo_types::{Polygon, Point};
        fn boxed(text: &str, cx: f64, cy: f64, angle_deg: f64) -> OcrResult {
            let a = angle_deg.to_radians();
            let (c, s) = (a.cos(), a.sin());
            let half_w = 60.0;
            let half_h = 15.0;
            let corners = [(-half_w, -half_h), (half_w, -half_h), (half_w, half_h), (-half_w, half_h)];
            let pts: Vec<(f64, f64)> = corners
                .iter()
                .map(|(x, y)| (cx + x * c - y * s, cy + x * s + y * c))
                .collect();
            let ring: Vec<Point<f64>> = pts
                .iter()
                .chain(pts.first())
                .map(|(x, y)| Point::new(*x, *y))
                .collect();
            OcrResult {
                text: text.to_string(),
                confidence: 0.99,
                bounding_box: Polygon::new(ring.into(), vec![]),
            }
        }
        // Подпись слева, значение справа, вся строка наклонена на 12 градусов.
        let res = vec![
            boxed("Design Name", 200.0, 190.0, 12.0),
            boxed("2608", 300.0, 211.3, 12.0),
            boxed("Colour Name", 200.0, 290.0, 12.0),
            boxed("14", 300.0, 311.3, 12.0),
        ];
        let lines = results_to_lines(&res);
        let p = parse_label(&lines);
        assert_eq!(p.name, "2608");
        assert_eq!(p.color, "14");
    }

    fn solid(w: u32, h: u32, v: u8) -> DynamicImage {
        DynamicImage::ImageLuma8(GrayImage::from_pixel(w, h, image::Luma([v])))
    }

    /// Шахматка «текстоподобная»: резкие перепады яркости по всему кадру.
    fn checker(w: u32, h: u32, cell: u32) -> DynamicImage {
        let mut img = GrayImage::from_pixel(w, h, image::Luma([250]));
        for y in 0..h {
            for x in 0..w {
                if ((x / cell) + (y / cell)) % 2 == 0 {
                    img.put_pixel(x, y, image::Luma([20]));
                }
            }
        }
        DynamicImage::ImageLuma8(img)
    }

    #[test]
    fn frame_hint_rejects_dark_and_flat_frames() {
        assert!(frame_hint(&solid(320, 240, 0)).is_some());
        assert!(frame_hint(&solid(320, 240, 128)).is_some(), "ровный серый — без контраста");
        assert!(frame_hint(&solid(320, 240, 255)).is_some());
    }

    #[test]
    fn frame_hint_accepts_sharp_frame_and_rejects_blurred() {
        let sharp = checker(400, 300, 8);
        assert_eq!(frame_hint(&sharp), None);

        let blurred = DynamicImage::ImageLuma8(image::imageops::blur(&sharp.to_luma8(), 12.0));
        assert!(frame_hint(&blurred).is_some(), "сильный смаз должен отсекаться");
    }

    #[test]
    fn frame_hint_tolerates_real_looking_label() {
        // Светлый фон с редкими тёмными штрихами: как этикетка в кадре.
        let mut img = GrayImage::from_pixel(640, 480, image::Luma([235]));
        for i in 0..12 {
            for y in 60..400 {
                let x = 40 + i * 45;
                img.put_pixel(x, y, image::Luma([30]));
                img.put_pixel(x + 1, y, image::Luma([30]));
            }
        }
        assert_eq!(frame_hint(&DynamicImage::ImageLuma8(img)), None);
    }
}
