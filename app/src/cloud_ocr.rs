//! Облачный фолбэк распознавания этикетки (docs/PLAN.md §4).
//!
//! Один HTTPS-запрос на кадр, никаких моделей в APK. По умолчанию — OCR.space:
//! аккаунт не нужен, ключ `helloworld` публичный и ограничен по частоте, поэтому
//! в настройках можно указать свой. Сеть недоступна или лимит исчерпан — молча
//! остаёмся на локальном результате: сканер не должен ждать облако.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use neurocore::label::{parse_label, LabelLine, LabelParse};
use serde_json::Value;

const ENDPOINT: &str = "https://api.ocr.space/parse/image";
/// Публичный тестовый ключ OCR.space: работает без регистрации, лимит общий.
pub const DEFAULT_KEY: &str = "helloworld";
const TIMEOUT: Duration = Duration::from_secs(20);
/// Бесплатный тариф OCR.space — 500 запросов в сутки с одного IP; держим запас.
const DAILY_LIMIT: u64 = 400;
/// Не чаще одного запроса в 8 с: камера шлёт кадры потоком, облако — не для потока.
const MIN_GAP_MS: u64 = 8_000;

static CONFIG: Mutex<Option<CloudConfig>> = Mutex::new(None);
static CONFIG_PATH: Mutex<Option<PathBuf>> = Mutex::new(None);
static LAST_CALL_MS: AtomicU64 = AtomicU64::new(0);
static CALLS_TODAY: AtomicU64 = AtomicU64::new(0);
static DAY_START: AtomicU64 = AtomicU64::new(0);
/// Последний результат пришёл из облака (для пометки в интерфейсе).
static LAST_CLOUD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[derive(Clone, Debug, PartialEq)]
pub struct CloudConfig {
    pub enabled: bool,
    pub api_key: String,
}

impl Default for CloudConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            api_key: DEFAULT_KEY.to_string(),
        }
    }
}

impl CloudConfig {
    fn key(&self) -> &str {
        let k = self.api_key.trim();
        if k.is_empty() {
            DEFAULT_KEY
        } else {
            k
        }
    }
}

/// Текст этикетки из ответа OCR.space. Пустой вектор — «облако ничего не прочло».
pub fn text_from_response(body: &str) -> Result<Vec<String>, String> {
    let v: Value = serde_json::from_str(body).map_err(|e| format!("ответ облака не JSON: {e}"))?;
    if let Some(true) = v.get("IsErroredOnProcessing").and_then(Value::as_bool) {
        let msg = v
            .get("ErrorMessage")
            .map(describe_error)
            .unwrap_or_else(|| "облако вернуло ошибку".to_string());
        return Err(msg);
    }
    let mut lines = Vec::new();
    if let Some(results) = v.get("ParsedResults").and_then(Value::as_array) {
        for r in results {
            let Some(text) = r.get("ParsedText").and_then(Value::as_str) else {
                continue;
            };
            lines.extend(
                text.lines()
                    .map(|l| l.trim_end_matches('\r').trim().to_string())
                    .filter(|l| !l.is_empty()),
            );
        }
    }
    Ok(lines)
}

fn describe_error(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(items) => items
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(" "),
        other => other.to_string(),
    }
}

/// Максимальная длинная сторона отправляемого кадра (A18: меньше трафика).
pub const UPLOAD_MAX_SIDE: u32 = 1024;
/// Качество JPEG для облака: 80 достаточно для текста, файл в 2–3 раза легче.
pub const UPLOAD_QUALITY: u8 = 80;
/// Доля краёв кадра, которая отбрасывается: этикетку снимают по центру,
/// а поля кадра — стены и пол, они только раздувают запрос.
const EDGE_TRIM: f32 = 0.06;

/// JPEG-кадр для отправки: центральная часть, не больше 1024 px по длинной стороне.
fn jpeg_for_upload(img: &image::DynamicImage) -> Result<Vec<u8>, String> {
    let rgb = img.to_rgb8();
    let (w, h) = rgb.dimensions();
    let (tw, th) = (
        ((w as f32 * EDGE_TRIM).round() as u32).min(w / 3),
        ((h as f32 * EDGE_TRIM).round() as u32).min(h / 3),
    );
    let (cw, ch) = (w.saturating_sub(tw * 2).max(1), h.saturating_sub(th * 2).max(1));
    let trimmed = image::imageops::crop_imm(&rgb, tw, th, cw, ch).to_image();
    let scale = (UPLOAD_MAX_SIDE as f32 / cw.max(ch) as f32).min(1.0);
    let small = if scale < 1.0 {
        let nw = ((cw as f32 * scale).round() as u32).max(1);
        let nh = ((ch as f32 * scale).round() as u32).max(1);
        image::imageops::resize(&trimmed, nw, nh, image::imageops::FilterType::Triangle)
    } else {
        trimmed
    };
    let mut buf: Vec<u8> = Vec::new();
    let mut cursor = std::io::Cursor::new(&mut buf);
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut cursor, UPLOAD_QUALITY)
        .encode_image(&image::DynamicImage::ImageRgb8(small))
        .map_err(|e| format!("не удалось сжать кадр: {e}"))?;
    Ok(buf)
}

/// Распознать этикетку в облаке. Ошибка означает «облако не помогло»:
/// вызывающий обязан оставить локальный результат.
pub fn recognize(cfg: &CloudConfig, img: &image::DynamicImage) -> Result<Vec<String>, String> {
    let jpeg = jpeg_for_upload(img)?;
    let boundary = "----neurogruzchik-boundary";
    let mut body: Vec<u8> = Vec::with_capacity(jpeg.len() + 1024);
    let mut field = |name: &str, value: &str| {
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        body.extend_from_slice(
            format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").as_bytes(),
        );
    };
    field("apikey", cfg.key());
    field("language", "rus");
    field("isOverlayRequired", "false");
    field("scale", "true");
    field("OCREngine", "2");
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(
        b"Content-Disposition: form-data; name=\"file\"; filename=\"label.jpg\"\r\nContent-Type: image/jpeg\r\n\r\n",
    );
    body.extend_from_slice(&jpeg);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

    let agent = ureq::AgentBuilder::new().timeout(TIMEOUT).build();
    let resp = agent
        .post(ENDPOINT)
        .set(
            "Content-Type",
            &format!("multipart/form-data; boundary={boundary}"),
        )
        .send_bytes(&body)
        .map_err(|e| format!("облако недоступно: {e}"))?;
    let text = resp
        .into_string()
        .map_err(|e| format!("ответ облака не прочитан: {e}"))?;
    let lines = text_from_response(&text)?;
    if lines.is_empty() {
        return Err("облако не нашло текста на этикетке".to_string());
    }
    Ok(lines)
}

/// Строки облака в разметку разбора: каждая строка — свой ряд таблицы.
pub fn lines_to_label_lines(lines: &[String]) -> Vec<LabelLine> {
    lines
        .iter()
        .enumerate()
        .map(|(i, t)| LabelLine {
            text: t.clone(),
            x: 0.0,
            y: (i as f64) * 20.0,
        })
        .collect()
}

pub fn parse_cloud_lines(lines: &[String]) -> LabelParse {
    parse_label(&lines_to_label_lines(lines))
}

/// Текущие настройки. Первый вызов читает файл, если он задан через [`init`].
pub fn config() -> CloudConfig {
    let mut guard = CONFIG.lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        let loaded = CONFIG_PATH
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .map(|v| CloudConfig {
                enabled: v.get("enabled").and_then(Value::as_bool).unwrap_or(true),
                api_key: v
                    .get("api_key")
                    .and_then(Value::as_str)
                    .unwrap_or(DEFAULT_KEY)
                    .to_string(),
            })
            .unwrap_or_default();
        *guard = Some(loaded);
    }
    guard.clone().unwrap_or_default()
}

/// Задать каталог данных приложения; дальше настройки живут в `cloud_ocr.json`.
pub fn init(data_dir: &std::path::Path) {
    let mut p = CONFIG_PATH.lock().unwrap_or_else(|e| e.into_inner());
    *p = Some(data_dir.join("cloud_ocr.json"));
}

pub fn set_config(cfg: CloudConfig) {
    {
        let mut guard = CONFIG.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some(cfg.clone());
    }
    let path = CONFIG_PATH.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(p) = path {
        let json = format!(
            "{{\"enabled\":{},\"api_key\":{}}}",
            cfg.enabled,
            serde_json::to_string(cfg.api_key.trim()).unwrap_or_else(|_| "\"\"".to_string())
        );
        let _ = std::fs::write(p, json);
    }
}

pub fn last_was_cloud() -> bool {
    LAST_CLOUD.load(Ordering::Relaxed)
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn day_number(ms: u64) -> u64 {
    ms / 86_400_000
}

/// Можно ли сейчас идти в облако: включено, не чаще MIN_GAP_MS, не больше DAILY_LIMIT.
fn quota_ok(now: u64) -> bool {
    let last = LAST_CALL_MS.load(Ordering::Relaxed);
    if last != 0 && now.saturating_sub(last) < MIN_GAP_MS {
        return false;
    }
    let day = day_number(now);
    if DAY_START.load(Ordering::Relaxed) != day {
        DAY_START.store(day, Ordering::Relaxed);
        CALLS_TODAY.store(0, Ordering::Relaxed);
    }
    CALLS_TODAY.load(Ordering::Relaxed) < DAILY_LIMIT
}

/// Облачный фолбэк для одного кадра: `None` — облако не помогло (или нельзя).
pub fn try_recognize(img: &image::DynamicImage) -> Option<LabelParse> {
    let cfg = config();
    if !cfg.enabled {
        return None;
    }
    let now = now_ms();
    if !quota_ok(now) {
        return None;
    }
    LAST_CALL_MS.store(now, Ordering::Relaxed);
    CALLS_TODAY.fetch_add(1, Ordering::Relaxed);
    match recognize(&cfg, img) {
        Ok(lines) => Some(parse_cloud_lines(&lines)),
        Err(_) => None,
    }
}

pub fn mark_cloud(was: bool) {
    LAST_CLOUD.store(was, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;
    const OK: &str = r#"{
        "ParsedResults": [{"ParsedText": "Ткань Футер\r\nЦвет: синий\r\nМетраж 50 м\r\n"}],
        "IsErroredOnProcessing": false,
        "ErrorMessage": null
    }"#;

    #[test]
    fn reads_lines_from_ocr_space_answer() {
        let lines = text_from_response(OK).unwrap();
        assert_eq!(lines, vec!["Ткань Футер", "Цвет: синий", "Метраж 50 м"]);
    }

    #[test]
    fn reports_processing_error_with_message() {
        let body = r#"{"IsErroredOnProcessing": true, "ErrorMessage": ["You may only perform this action every 1s"]}"#;
        let err = text_from_response(body).unwrap_err();
        assert!(err.contains("every 1s"), "текст ошибки потерян: {err}");
    }

    #[test]
    fn empty_answer_is_not_an_error_but_no_text() {
        let body = r#"{"ParsedResults": [], "IsErroredOnProcessing": false}"#;
        assert!(text_from_response(body).unwrap().is_empty());
    }

    #[test]
    fn broken_json_is_reported_not_panicking() {
        assert!(text_from_response("<html>502</html>").is_err());
    }

    #[test]
    fn upload_jpeg_fits_limits_and_is_quick() {
        let img = image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(1280, 720, |x, y| {
            image::Rgb([(x % 251) as u8, (y % 241) as u8, 140])
        }));
        let t = std::time::Instant::now();
        let buf = jpeg_for_upload(&img).unwrap();
        let ms = t.elapsed().as_millis();
        assert!(buf.len() < 220_000, "JPEG {} Б — слишком тяжёлый для облака", buf.len());
        // Время меряем только в релизной сборке: отладочный кодировщик `image`
        // в разы медленнее, а параллельный прогон тестов делает замер случайным.
        if !cfg!(debug_assertions) {
            assert!(ms < 200, "кодирование {} мс — медленнее бюджета", ms);
        }
        let back = image::load_from_memory(&buf).unwrap();
        assert!(back.width().max(back.height()) <= UPLOAD_MAX_SIDE);
    }

    #[test]
    fn cloud_lines_become_label_fields() {
        let lines = vec![
            "Design Name Футер".to_string(),
            "Colour Name синий".to_string(),
            "Net Meters 50".to_string(),
        ];
        let p = parse_cloud_lines(&lines);
        assert_eq!(p.name, "Футер");
        assert_eq!(p.color, "синий");
        assert_eq!(p.meters, Some(50.0));
    }

    #[test]
    fn default_key_is_used_when_field_is_blank() {
        let cfg = CloudConfig {
            enabled: true,
            api_key: "   ".to_string(),
        };
        assert_eq!(cfg.key(), DEFAULT_KEY);
    }
}
