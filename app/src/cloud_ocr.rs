//! Облачный фолбэк распознавания этикетки (docs/PLAN.md §4.1).
//!
//! Один HTTPS-запрос на кадр, никаких моделей в APK. Поставщик выбирается в
//! настройках: Google Drive (по умолчанию; вход в аккаунт, фото → Google Документ
//! → текст) или OCR.space (аккаунт не нужен, 500 запросов в сутки с IP, ключ
//! `helloworld` публичный). Сеть недоступна, лимит исчерпан или вход в Google не
//! выполнен — молча остаёмся на локальном результате: сканер не ждёт облако.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use neurocore::label::{parse_label, LabelLine, LabelParse};
use serde_json::Value;

use crate::google_ocr::{self, GoogleConfig};

const ENDPOINT: &str = "https://api.ocr.space/parse/image";
/// Публичный тестовый ключ OCR.space: работает без регистрации, лимит общий.
pub const DEFAULT_KEY: &str = "helloworld";
const TIMEOUT: Duration = Duration::from_secs(20);
/// Бесплатный тариф OCR.space — 500 запросов в сутки с одного IP; держим запас.
const DAILY_LIMIT: u64 = 400;
/// Не чаще одного запроса в 8 с: камера шлёт кадры потоком, облако — не для потока.
const MIN_GAP_MS: u64 = 8_000;
/// Google считает только квоту проекта (суточного лимита на IP нет), поэтому
/// при входе через Google авто-скан идёт чаще: облако — основной способ чтения.
const GOOGLE_GAP_MS: u64 = 2_500;
/// Пауза после отказа по лимиту: первый 429 — минута, повторный подряд — пять.
/// Долгая пауза сразу выглядела бы как «облако сломалось».
const LIMIT_PAUSE_FIRST_MS: u64 = 60_000;
const LIMIT_PAUSE_REPEAT_MS: u64 = 5 * 60 * 1000;

static CONFIG: Mutex<Option<CloudConfig>> = Mutex::new(None);
static CONFIG_PATH: Mutex<Option<PathBuf>> = Mutex::new(None);
static LAST_CALL_MS: AtomicU64 = AtomicU64::new(0);
static CALLS_TODAY: AtomicU64 = AtomicU64::new(0);
static DAY_START: AtomicU64 = AtomicU64::new(0);
/// Последний результат пришёл из облака (для пометки в интерфейсе).
static LAST_CLOUD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Последняя облачная попытка: когда, чем, чем кончилась (экран сканера).
static LAST_ATTEMPT_MS: AtomicU64 = AtomicU64::new(0);
static LAST_OK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static LAST_PROVIDER: AtomicU64 = AtomicU64::new(0);
static LAST_ERROR: Mutex<String> = Mutex::new(String::new());
/// До этого момента облако не трогаем: провайдер ответил 429.
static LIMIT_UNTIL: AtomicU64 = AtomicU64::new(0);
/// Сколько отказов по лимиту подряд: от этого зависит длина паузы.
static LIMIT_HITS: AtomicU64 = AtomicU64::new(0);
/// Авто-запрос уже в полёте: второй кадр не шлём, пока не ответил первый.
static AUTO_BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Что показать про облако: настройки, вход и последняя попытка.
#[derive(Clone, Debug, PartialEq)]
pub struct CloudStatus {
    pub enabled: bool,
    /// Сколько секунд ещё действует пауза после ответа 429.
    pub pause_left_sec: u64,
    pub provider: CloudProvider,
    pub google_authorized: bool,
    pub calls_today: u64,
    pub daily_limit: u64,
    pub last_attempt_ms: u64,
    pub last_ok: bool,
    pub last_provider: Option<CloudProvider>,
    pub last_error: String,
}

pub fn status() -> CloudStatus {
    let cfg = config();
    let provider = match LAST_PROVIDER.load(Ordering::Relaxed) {
        1 => Some(CloudProvider::Google),
        2 => Some(CloudProvider::OcrSpace),
        _ => None,
    };
    let now = now_ms();
    let until = LIMIT_UNTIL.load(Ordering::Relaxed);
    CloudStatus {
        enabled: cfg.enabled,
        pause_left_sec: until.saturating_sub(now) / 1000,
        provider: cfg.provider,
        google_authorized: cfg.google.is_authorized(),
        calls_today: CALLS_TODAY.load(Ordering::Relaxed),
        daily_limit: DAILY_LIMIT,
        last_attempt_ms: LAST_ATTEMPT_MS.load(Ordering::Relaxed),
        last_ok: LAST_OK.load(Ordering::Relaxed),
        last_provider: provider,
        last_error: LAST_ERROR.lock().map(|e| e.clone()).unwrap_or_default(),
    }
}

fn ago(ms: u64, now: u64) -> String {
    let d = now.saturating_sub(ms) / 1000;
    match d {
        0..=4 => "только что".to_string(),
        5..=59 => format!("{d} с назад"),
        60..=3599 => format!("{} мин назад", d / 60),
        _ => format!("{} ч назад", d / 3600),
    }
}

impl CloudStatus {
    /// Строка для экрана сканера: видно, включено ли облако и был ли облачный скан.
    pub fn scanner_note(&self) -> String {
        if !self.enabled {
            return "Облако выключено: только локальное распознавание".to_string();
        }
        let who = match (self.provider, self.google_authorized) {
            (CloudProvider::Google, true) => "Google (вход выполнен)".to_string(),
            (CloudProvider::Google, false) => {
                "Google без входа — сейчас работает OCR.space".to_string()
            }
            (CloudProvider::OcrSpace, _) => {
                format!("OCR.space, сегодня {} из {}", self.calls_today, self.daily_limit)
            }
        };
        if self.pause_left_sec > 0 {
            let mins = self.pause_left_sec.div_ceil(60).max(1);
            return format!(
                "Облако: {who}. Провайдер ответил «слишком часто», пауза ещё {mins} мин, дальше снова пробуем"
            );
        }
        let last = if self.last_attempt_ms == 0 {
            "облачных сканов ещё не было".to_string()
        } else {
            let name = self.last_provider.map(|p| p.title()).unwrap_or("облако");
            let tail = if self.last_ok {
                "прочитано".to_string()
            } else if self.last_error.is_empty() {
                "не помогло".to_string()
            } else {
                format!("не помогло: {}", self.last_error)
            };
            format!(
                "последний облачный скан: {name}, {} — {tail}",
                ago(self.last_attempt_ms, now_ms())
            )
        };
        format!("Облако: {who}. {last}")
    }

    /// Короткая строка для настроек: состояние входа и лимита.
    pub fn settings_note(&self) -> String {
        if !self.enabled {
            return "Облачное распознавание выключено: сканер работает только локально.".to_string();
        }
        match (self.provider, self.google_authorized) {
            (CloudProvider::Google, true) => {
                "Google: вход выполнен, фото уходит в Google Документ и возвращается текстом.".to_string()
            }
            (CloudProvider::Google, false) => {
                "Google выбран, но входа нет: пока работает OCR.space. Войдите, чтобы включить Google.".to_string()
            }
            (CloudProvider::OcrSpace, _) => format!(
                "OCR.space: без аккаунта, 500 запросов в сутки с одного IP. Сегодня {} из {}.",
                self.calls_today, self.daily_limit
            ),
        }
    }
}

/// Поставщик облачного OCR (PLAN §4.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloudProvider {
    Google,
    OcrSpace,
}

impl CloudProvider {
    pub fn as_str(self) -> &'static str {
        match self {
            CloudProvider::Google => "google",
            CloudProvider::OcrSpace => "ocr_space",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "ocr_space" => CloudProvider::OcrSpace,
            _ => CloudProvider::Google,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            CloudProvider::Google => "Google",
            CloudProvider::OcrSpace => "OCR.space",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CloudConfig {
    pub enabled: bool,
    pub provider: CloudProvider,
    pub api_key: String,
    pub google: GoogleConfig,
    /// Историческое поле: раньше означало «спросили один раз». Сейчас окно
    /// показывается при каждом запуске, поле остаётся для совместимости файла.
    pub google_asked: bool,
}

impl Default for CloudConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            provider: CloudProvider::Google,
            api_key: DEFAULT_KEY.to_string(),
            google: GoogleConfig::default(),
            google_asked: false,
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
    recognize_jpeg(cfg, &jpeg)
}

/// OCR.space по готовому JPEG: один multipart-запрос.
pub fn recognize_jpeg(cfg: &CloudConfig, jpeg: &[u8]) -> Result<Vec<String>, String> {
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
    body.extend_from_slice(jpeg);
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

/// Длина паузы по числу отказов подряд: 1 → минута, 2 и больше → пять минут.
pub fn pause_for_hits(hits: u64) -> u64 {
    if hits >= 2 {
        LIMIT_PAUSE_REPEAT_MS
    } else {
        LIMIT_PAUSE_FIRST_MS
    }
}

/// Отказ по лимиту провайдера (429, «rate limit», «too many»): нужна пауза,
/// а не повтор на следующем кадре.
pub fn is_limit_error(message: &str) -> bool {
    let m = message.to_lowercase();
    m.contains("429")
        || m.contains("rate limit")
        || m.contains("too many")
        || m.contains("limit")
        || m.contains("perform this action every")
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
                provider: CloudProvider::from_str(
                    v.get("provider").and_then(Value::as_str).unwrap_or("google"),
                ),
                api_key: v
                    .get("api_key")
                    .and_then(Value::as_str)
                    .unwrap_or(DEFAULT_KEY)
                    .to_string(),
                google: {
                    let mut g = GoogleConfig {
                        client_id: v
                            .get("google")
                            .and_then(|g| g.get("client_id"))
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        client_secret: v
                            .get("google")
                            .and_then(|g| g.get("client_secret"))
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        android_client_id: v
                            .get("google")
                            .and_then(|g| g.get("android_client_id"))
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        access_token: v
                            .get("google")
                            .and_then(|g| g.get("access_token"))
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        access_expires: v
                            .get("google")
                            .and_then(|g| g.get("access_expires"))
                            .and_then(Value::as_i64)
                            .unwrap_or(0),
                        refresh_token: v
                            .get("google")
                            .and_then(|g| g.get("refresh_token"))
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                    };
                    // В файле ключей нет — берём вшитые при сборке; сохранённые не трогаем.
                    let built = GoogleConfig::default();
                    if g.client_id.trim().is_empty() {
                        g.client_id = built.client_id;
                    }
                    if g.client_secret.trim().is_empty() {
                        g.client_secret = built.client_secret;
                    }
                    if g.android_client_id.trim().is_empty() {
                        g.android_client_id = built.android_client_id;
                    }
                    g
                },
                google_asked: v.get("google_asked").and_then(Value::as_bool).unwrap_or(false),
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
        let q = |v: &str| serde_json::to_string(v).unwrap_or_else(|_| "\"\"".to_string());
        let json = format!(
            "{{\"enabled\":{},\"provider\":{},\"api_key\":{},\"google_asked\":{},\"google\":{{\"client_id\":{},\"client_secret\":{},\"android_client_id\":{},\"refresh_token\":{},\"access_token\":{},\"access_expires\":{}}}}}",
            cfg.enabled,
            q(cfg.provider.as_str()),
            q(cfg.api_key.trim()),
            cfg.google_asked,
            q(cfg.google.client_id.trim()),
            q(cfg.google.client_secret.trim()),
            q(cfg.google.android_client_id.trim()),
            q(cfg.google.refresh_token.trim()),
            q(cfg.google.access_token.trim()),
            cfg.google.access_expires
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

fn reset_day(now: u64) {
    let day = day_number(now);
    if DAY_START.load(Ordering::Relaxed) != day {
        DAY_START.store(day, Ordering::Relaxed);
        CALLS_TODAY.store(0, Ordering::Relaxed);
    }
}

/// Единое решение по авто-запросу: пауза провайдера, стоп после 429, суточный
/// лимит. Порог передаётся снаружи: у Google он короче, и оба пути (`auto_due` и
/// сам запрос из потока) обязаны спрашивать одно и то же.
fn auto_ready(now: u64, last: u64, gap: u64, limit_until: u64, calls_today: u64) -> bool {
    if now < limit_until {
        return false;
    }
    if last != 0 && now.saturating_sub(last) < gap {
        return false;
    }
    calls_today < DAILY_LIMIT
}

/// Состояние счётчиков на момент решения: отдельным значением, чтобы решение
/// проверялось без гонки с другими запросами.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct AutoState {
    pub last: u64,
    pub limit_until: u64,
    pub calls_today: u64,
}

/// Решение по авто-запросу для конкретного конфига и состояния: пауза берётся
/// у провайдера, поэтому Google ходит в облако чаще OCR.space.
pub(crate) fn auto_ready_with(cfg: &CloudConfig, now: u64, st: AutoState) -> bool {
    if !cfg.enabled {
        return false;
    }
    let gap = auto_gap_ms(cfg.provider, cfg.google.is_authorized());
    auto_ready(now, st.last, gap, st.limit_until, st.calls_today)
}

/// Снимок боевого состояния для авто-запроса из потока камеры.
pub fn auto_ready_now() -> bool {
    let now = now_ms();
    reset_day(now);
    auto_ready_with(
        &config(),
        now,
        AutoState {
            last: LAST_CALL_MS.load(Ordering::Relaxed),
            limit_until: LIMIT_UNTIL.load(Ordering::Relaxed),
            calls_today: CALLS_TODAY.load(Ordering::Relaxed),
        },
    )
}

fn daily_limit_left(now: u64) -> bool {
    if now < LIMIT_UNTIL.load(Ordering::Relaxed) {
        return false;
    }
    reset_day(now);
    CALLS_TODAY.load(Ordering::Relaxed) < DAILY_LIMIT
}

fn charge(now: u64) {
    LAST_CALL_MS.store(now, Ordering::Relaxed);
    CALLS_TODAY.fetch_add(1, Ordering::Relaxed);
    LAST_ATTEMPT_MS.store(now, Ordering::Relaxed);
}

/// Один облачный запрос по кадру с записью в статус (кто ответил и чем кончилось).
fn run_cloud(cfg: &CloudConfig, img: &image::DynamicImage) -> Result<LabelParse, String> {
    // Google выбран, но входа нет — молча работаем через OCR.space (PLAN §4.1).
    let used_google = cfg.provider == CloudProvider::Google && cfg.google.is_authorized();
    LAST_PROVIDER.store(if used_google { 1 } else { 2 }, Ordering::Relaxed);
    let result = if used_google {
        jpeg_for_upload(img).and_then(|jpeg| {
            // Токен телефона живёт час и не имеет refresh: по истечении берём новый.
            let token = google_ocr::token(&cfg.google).or_else(|e| {
                if cfg.google.android_client_id.trim().is_empty() {
                    Err(e)
                } else {
                    google_ocr::phone_token()
                }
            })?;
            // Обновлённый по refresh токен сохраняем: иначе каждый кадр ходил бы
            // за новым токеном отдельным запросом.
            if token.value != cfg.google.access_token || token.expires != cfg.google.access_expires {
                let mut fresh = config();
                fresh.google.access_token = token.value.clone();
                fresh.google.access_expires = token.expires;
                set_config(fresh);
            }
            google_ocr::recognize_with(&cfg.google, &token.value, &jpeg)
        })
    } else {
        recognize(cfg, img)
    };
    match result {
        Ok(lines) => {
            LIMIT_HITS.store(0, Ordering::Relaxed);
            LAST_OK.store(true, Ordering::Relaxed);
            if let Ok(mut e) = LAST_ERROR.lock() {
                e.clear();
            }
            Ok(parse_cloud_lines(&lines))
        }
        Err(e) => {
            LAST_OK.store(false, Ordering::Relaxed);
            if is_limit_error(&e) {
                let hits = LIMIT_HITS.fetch_add(1, Ordering::Relaxed) + 1;
                LIMIT_UNTIL.store(now_ms() + pause_for_hits(hits), Ordering::Relaxed);
            }
            if let Ok(mut slot) = LAST_ERROR.lock() {
                *slot = e.clone();
            }
            Err(e)
        }
    }
}

/// Облачный фолбэк для одного кадра: `None` — облако не помогло (или нельзя).
pub fn try_recognize(img: &image::DynamicImage) -> Option<LabelParse> {
    recognize_if(img, auto_ready_now())
}

/// Отправка при известной готовности: гейт вынесен значением, поэтому «не
/// готов» проверяется тестом без сети.
fn recognize_if(img: &image::DynamicImage, ready: bool) -> Option<LabelParse> {
    let cfg = config();
    if !cfg.enabled || !ready {
        return None;
    }
    let now = now_ms();
    charge(now);
    run_cloud(&cfg, img).ok()
}

/// Ручной облачный скан по кнопке: игнорирует паузу между кадрами, но не
/// суточный лимит. Возвращает разбор и причину ошибки для интерфейса.
pub fn recognize_now(img: &image::DynamicImage) -> Result<LabelParse, String> {
    let cfg = config();
    if !cfg.enabled {
        return Err("облако выключено в настройках".to_string());
    }
    let now = now_ms();
    if !daily_limit_left(now) {
        return Err(format!("суточный лимит облака исчерпан: {DAILY_LIMIT}"));
    }
    charge(now);
    run_cloud(&cfg, img)
}

/// Нужно ли спросить про вход в Google. Спрашиваем при каждом запуске, пока
/// выбран Google и входа нет: кладовщик должен видеть окно авторизации, а не
/// молча работать через чужой сервис. Отказ переключает облако на OCR.space.
pub fn should_ask_google(cfg: &CloudConfig) -> bool {
    cfg.enabled && cfg.provider == CloudProvider::Google && !cfg.google.is_authorized()
}

/// Применить результат входа: токены в конфиг, облако переходит на Google.
pub fn apply_login(cfg: &mut CloudConfig, ok: &crate::google_ocr::LoginOk) {
    if !ok.refresh.is_empty() {
        cfg.google.refresh_token = ok.refresh.clone();
    }
    if !ok.access.is_empty() {
        cfg.google.access_token = ok.access.clone();
        cfg.google.access_expires = ok.expires;
    }
    cfg.google_asked = true;
    cfg.provider = CloudProvider::Google;
}

/// Выход из Google: стираем оба вида токенов — постоянный и часовой с телефона.
/// Иначе после «выхода» вход оставался бы живым до конца часа.
pub fn sign_out_google(cfg: &mut CloudConfig) {
    cfg.google.refresh_token.clear();
    cfg.google.access_token.clear();
    cfg.google.access_expires = 0;
}

/// Отказ от входа: облако переходит на OCR.space, Google больше не навязывается
/// до тех пор, пока способ не выберут снова в настройках.
pub fn decline_google(cfg: &mut CloudConfig) {
    cfg.google_asked = true;
    cfg.provider = CloudProvider::OcrSpace;
}

/// Пауза между авто-запросами: у Google суточного лимита нет, у OCR.space есть.
pub fn auto_gap_ms(provider: CloudProvider, google_authorized: bool) -> u64 {
    if provider == CloudProvider::Google && google_authorized {
        GOOGLE_GAP_MS
    } else {
        MIN_GAP_MS
    }
}

/// Пора ли отправить кадр в облако из потока камеры: облако включено, квота
/// есть, пауза после 429 не идёт, прошлый авто-запрос уже ответил.
pub fn auto_due() -> bool {
    auto_ready_now()
}

/// Занять слот авто-запроса. `false` — уже идёт другой: кадр пропускаем, а не
/// копим очередь запросов.
pub fn begin_auto() -> bool {
    begin_auto_with(auto_due())
}

/// Занятие слота при известной готовности: так «второй запрос поверх первого»
/// проверяется тестом без сети и без общих счётчиков.
fn begin_auto_with(ready: bool) -> bool {
    if !ready {
        return false;
    }
    !AUTO_BUSY.swap(true, Ordering::SeqCst)
}

pub fn end_auto() {
    AUTO_BUSY.store(false, Ordering::SeqCst);
}

/// Занятость авто-запроса снимается при любом выходе, включая панику в потоке:
/// иначе одно падение в разборе ответа глушило авто-облако до перезапуска.
pub struct AutoGuard;

impl Drop for AutoGuard {
    fn drop(&mut self) {
        end_auto();
    }
}

/// Ручной скан забрал кадр: авто-фолбэк не тратит второй запрос в ту же секунду.
pub fn hold_auto() {
    LAST_CALL_MS.store(now_ms(), Ordering::Relaxed);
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

    fn st(
        enabled: bool,
        provider: CloudProvider,
        authorized: bool,
        last: Option<(u64, bool, CloudProvider, &str)>,
        calls: u64,
    ) -> CloudStatus {
        CloudStatus {
            enabled,
            pause_left_sec: 0,
            provider,
            google_authorized: authorized,
            calls_today: calls,
            daily_limit: DAILY_LIMIT,
            last_attempt_ms: last.map(|l| l.0).unwrap_or(0),
            last_ok: last.map(|l| l.1).unwrap_or(false),
            last_provider: last.map(|l| l.2),
            last_error: last.map(|l| l.3.to_string()).unwrap_or_default(),
        }
    }

    #[test]
    fn auto_gap_is_shorter_for_google() {
        assert_eq!(auto_gap_ms(CloudProvider::Google, true), 2_500);
        assert_eq!(
            auto_gap_ms(CloudProvider::Google, false),
            8_000,
            "без входа в Google работает OCR.space со своим лимитом"
        );
        assert_eq!(auto_gap_ms(CloudProvider::OcrSpace, true), 8_000);
    }

    /// Решает не чистая пауза, а тот же порог в самом гейте: у авторизованного
    /// Google кадр уходит через 2,5 с, у OCR.space — только через 8 с.
    /// Тесты, трогающие слот авто-запроса, идут по очереди: иначе один снимает
    /// занятость, пока другой проверяет, что страж её снял.
    static AUTO_SLOT: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn auto_gate_uses_provider_gap() {
        let now = 1_000_000u64;
        let mut cfg = CloudConfig {
            enabled: true,
            provider: CloudProvider::Google,
            ..CloudConfig::default()
        };
        cfg.google.client_id = "host-test.apps.googleusercontent.com".into();
        cfg.google.client_secret = "secret".into();
        cfg.google.access_token = "ya29.phone".into();
        cfg.google.access_expires = crate::google_ocr::now_secs() + 1800;
        let st = |last: u64| AutoState {
            last,
            limit_until: 0,
            calls_today: 0,
        };
        assert!(
            auto_ready_with(&cfg, now, st(now - 3_000)),
            "через 3 с при Google отправляем"
        );
        cfg.provider = CloudProvider::OcrSpace;
        assert!(
            !auto_ready_with(&cfg, now, st(now - 3_000)),
            "через 3 с при OCR.space ещё ждём"
        );
        assert!(
            auto_ready_with(&cfg, now, st(now - 9_000)),
            "через 9 с отправляем и на OCR.space"
        );
        cfg.enabled = false;
        assert!(
            !auto_ready_with(&cfg, now, st(0)),
            "облако выключено — не отправляем"
        );
        cfg.enabled = true;
        assert!(
            !auto_ready_with(
                &cfg,
                now,
                AutoState {
                    last: 0,
                    limit_until: now + 60_000,
                    calls_today: 0
                }
            ),
            "пауза после 429 сильнее готовности"
        );
        assert!(
            !auto_ready_with(
                &cfg,
                now,
                AutoState {
                    last: 0,
                    limit_until: 0,
                    calls_today: DAILY_LIMIT
                }
            ),
            "суточный лимит закрывает авто-облако"
        );
        assert!(
            auto_ready_with(&cfg, now, st(0)),
            "первый кадр уходит сразу"
        );
    }

    /// Кадры камеры уходят в облако сами: слот занимается без кнопки, второй
    /// запрос поверх идущего не отправляется, после ответа облако снова готово.
    #[test]
    fn auto_cloud_takes_frames_without_a_button() {
        let _lock = AUTO_SLOT.lock().unwrap_or_else(|e| e.into_inner());
        end_auto();
        assert!(begin_auto_with(true), "первый кадр камеры не ушёл в облако");
        assert!(!begin_auto_with(true), "второй запрос поверх идущего");
        end_auto();
        assert!(begin_auto_with(true), "после ответа облако не готово");
        end_auto();
        assert!(!begin_auto_with(false), "слот занят без готовности");
        let src = include_str!("cloud_ocr.rs");
        let body = crate::test_util::body_of(
            src,
            "pub fn begin_auto() -> bool {",
        );
        assert!(
            body.contains("auto_due()"),
            "begin_auto не спрашивает готовность"
        );
    }

    /// Паника в авто-потоке не должна глушить авто-облако до перезапуска.
    #[test]
    fn auto_busy_is_released_after_panic() {
        let _lock = AUTO_SLOT.lock().unwrap_or_else(|e| e.into_inner());
        AUTO_BUSY.store(true, Ordering::SeqCst);
        let fell = std::panic::catch_unwind(|| {
            let _slot = AutoGuard;
            panic!("сбой в разборе ответа");
        });
        assert!(fell.is_err(), "паника не дошла до стража");
        assert!(
            !AUTO_BUSY.load(Ordering::SeqCst),
            "занятость авто-запроса осталась после паники"
        );
    }

    /// Гейт стоит в самом пути отправки: «не готов» — запроса нет вовсе.
    #[test]
    fn recognize_if_skips_when_not_ready() {
        let img = image::DynamicImage::ImageRgb8(image::RgbImage::new(8, 8));
        assert!(recognize_if(&img, false).is_none(), "отправили без готовности");
        let src = include_str!("cloud_ocr.rs");
        let body = crate::test_util::body_of(
            src,
            "pub fn try_recognize(img: &image::DynamicImage) -> Option<LabelParse> {",
        );
        assert!(
            body.contains("auto_ready_now()"),
            "try_recognize обходит гейт готовности"
        );
    }

    #[test]
    fn scanner_note_says_cloud_is_off() {
        let note = st(false, CloudProvider::Google, true, None, 0).scanner_note();
        assert!(note.contains("Облако выключено"), "нет явного выключения: {note}");
    }

    #[test]
    fn scanner_note_names_provider_and_last_scan() {
        let now = super::now_ms();
        let note = st(
            true,
            CloudProvider::Google,
            true,
            Some((now.saturating_sub(120_000), true, CloudProvider::Google, "")),
            1,
        )
        .scanner_note();
        assert!(note.contains("Google (вход выполнен)"), "нет поставщика: {note}");
        assert!(note.contains("последний облачный скан: Google"), "нет факта скана: {note}");
        assert!(note.contains("прочитано"), "нет результата: {note}");
        assert!(note.contains("мин назад"), "нет времени: {note}");
    }

    #[test]
    fn scanner_note_shows_google_fallback_and_errors() {
        let now = super::now_ms();
        let note = st(
            true,
            CloudProvider::Google,
            false,
            Some((now, false, CloudProvider::OcrSpace, "лимит")),
            0,
        )
        .scanner_note();
        assert!(note.contains("Google без входа"), "нет фолбэка: {note}");
        assert!(note.contains("OCR.space"), "не назван фактический поставщик: {note}");
        assert!(note.contains("не помогло: лимит"), "нет причины: {note}");
    }

    #[test]
    fn scanner_note_counts_ocr_space_quota() {
        let note = st(true, CloudProvider::OcrSpace, false, None, 3).scanner_note();
        assert!(note.contains("сегодня 3 из"), "нет счётчика: {note}");
        assert!(note.contains("ещё не было"), "нет отметки об отсутствии сканов: {note}");
    }

    #[test]
    fn google_question_repeats_on_every_start_until_login() {
        let mut cfg = CloudConfig::default();
        cfg.google.client_id = "id".into();
        cfg.google.client_secret = "sec".into();
        cfg.google_asked = true; // спрашивали в прошлый запуск — это не отменяет вопрос
        assert!(
            should_ask_google(&cfg),
            "пока Google выбран и входа нет, окно авторизации показывается при каждом запуске"
        );
        cfg.google.access_token = "ya29.token".into();
        cfg.google.access_expires = super::now_ms() as i64 / 1000 + 3600;
        assert!(!should_ask_google(&cfg), "со входом окно не нужно");
    }

    #[test]
    fn login_result_is_applied_to_config() {
        let mut cfg = CloudConfig::default();
        cfg.google.client_id = "id".into();
        cfg.google.client_secret = "sec".into();
        cfg.provider = CloudProvider::OcrSpace;
        let ok = crate::google_ocr::LoginOk {
            access: "ya29.phone".into(),
            refresh: String::new(),
            expires: super::now_ms() as i64 / 1000 + 3300,
        };
        apply_login(&mut cfg, &ok);
        assert_eq!(cfg.provider, CloudProvider::Google, "вход возвращает Google");
        assert_eq!(cfg.google.access_token, "ya29.phone");
        assert_eq!(cfg.google.access_expires, ok.expires);
        assert!(cfg.google.is_authorized(), "токен телефона считается входом");
    }

    #[test]
    fn sign_out_drops_phone_token_too() {
        let mut cfg = CloudConfig {
            google: GoogleConfig {
                client_id: "id".into(),
                client_secret: "sec".into(),
                ..GoogleConfig::default()
            },
            ..CloudConfig::default()
        };
        cfg.google.access_token = "ya29.token".into();
        cfg.google.access_expires = super::now_ms() as i64 / 1000 + 3600;
        assert!(cfg.google.is_authorized(), "часовой токен считается входом");
        sign_out_google(&mut cfg);
        assert!(
            !cfg.google.is_authorized(),
            "после выхода токен телефона не должен давать вход"
        );
    }

    #[test]
    fn decline_switches_cloud_to_ocr_space() {
        let mut cfg = CloudConfig::default();
        assert_eq!(cfg.provider, CloudProvider::Google);
        decline_google(&mut cfg);
        assert_eq!(cfg.provider, CloudProvider::OcrSpace, "отказ переключает на OCR.space");
        assert!(!should_ask_google(&cfg), "после отказа про Google больше не спрашиваем");
        assert!(!cfg.enabled || cfg.provider == CloudProvider::OcrSpace);
    }

    /// Реальный ответ OCR.space: текст этикетки достаётся из ParsedResults.
    #[test]
    fn limit_pause_grows_after_repeat() {
        assert_eq!(pause_for_hits(1), 60_000, "первый отказ — минута");
        assert_eq!(pause_for_hits(2), 300_000, "повтор подряд — пять минут");
        assert_eq!(pause_for_hits(9), 300_000, "дольше пяти минут не растёт");
    }

    #[test]
    fn note_explains_provider_pause() {
        let mut st = st(true, CloudProvider::OcrSpace, true, None, 0);
        st.pause_left_sec = 95;
        let n = st.scanner_note();
        assert!(n.contains("пауза"), "нет упоминания паузы: {n}");
        assert!(n.contains("2 мин"), "пауза округляется вверх до минут: {n}");
        st.pause_left_sec = 0;
        assert!(!st.scanner_note().contains("пауза"), "без паузы о ней не говорим");
    }

    #[test]
    fn limit_errors_are_recognised() {
        assert!(is_limit_error("облако недоступно: status code 429"));
        assert!(is_limit_error("You may only perform this action every 1s"));
        assert!(is_limit_error("Rate limit exceeded"));
        assert!(!is_limit_error("облако не нашло текста на этикетке"));
        assert!(!is_limit_error("нет сети"));
    }

    #[test]
    fn real_ocr_space_response_is_parsed() {
        let body = "{\"ParsedResults\":[{\"TextOverlay\":{\"Lines\":[],\"HasOverlay\":false,\"Message\":\"Text overlay is not provided as it is not requested\"},\"TextOrientation\":\"0\",\"FileParseExitCode\":1,\"ParsedText\":\"Ткань Футер\\r\\nЦвет: синий\\r\\n\",\"ErrorMessage\":\"\",\"ErrorDetails\":\"\"}],\"OCRExitCode\":1,\"IsErroredOnProcessing\":false,\"ProcessingTimeInMilliseconds\":\"947\"}";
        let lines = text_from_response(body).expect("ответ разобран");
        assert_eq!(lines, vec!["Ткань Футер".to_string(), "Цвет: синий".to_string()]);
    }

    #[test]
    fn settings_note_explains_each_state() {
        assert!(st(false, CloudProvider::Google, true, None, 0)
            .settings_note()
            .contains("выключено"));
        assert!(st(true, CloudProvider::Google, true, None, 0)
            .settings_note()
            .contains("вход выполнен"));
        assert!(st(true, CloudProvider::Google, false, None, 0)
            .settings_note()
            .contains("входа нет"));
        assert!(st(true, CloudProvider::OcrSpace, false, None, 7)
            .settings_note()
            .contains("7 из"));
    }

    #[test]
    fn config_roundtrip_keeps_provider_and_google() {
        let dir = std::env::temp_dir().join(format!("ng-cloud-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        init(&dir);
        let cfg = CloudConfig {
            enabled: false,
            provider: CloudProvider::OcrSpace,
            api_key: "k".into(),
            google: GoogleConfig {
                client_id: "id".into(),
                client_secret: "sec".into(),
                android_client_id: "android-id".into(),
                refresh_token: "ref".into(),
                access_token: "ya29.phone".into(),
                access_expires: 1_900_000_000,
            },
            google_asked: true,
        };
        set_config(cfg.clone());
        // Сбросить кэш: читаем из файла заново.
        *CONFIG.lock().unwrap() = None;
        assert_eq!(config(), cfg);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ask_google_follows_selected_provider() {
        let mut cfg = CloudConfig::default();
        assert!(should_ask_google(&cfg), "по умолчанию Google без входа — спросить");
        cfg.enabled = false;
        assert!(!should_ask_google(&cfg), "выключенное облако не спрашиваем");
        cfg.enabled = true;
        cfg.provider = CloudProvider::OcrSpace;
        assert!(!should_ask_google(&cfg), "OCR.space не требует входа");
    }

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
            api_key: "   ".to_string(),
            ..CloudConfig::default()
        };
        assert_eq!(cfg.key(), DEFAULT_KEY);
    }
}
