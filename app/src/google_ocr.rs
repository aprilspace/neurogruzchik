//! Google Drive OCR (docs/PLAN.md §4.1): фото этикетки конвертируется в Google
//! Документ, текст выгружается обратно. Ответ 2–5 с, денег не требует.
//!
//! Авторизация — OAuth 2.0, Authorization Code + PKCE. Приложение открывает
//! браузер телефона и ждёт redirect на `http://127.0.0.1:<порт>`, который ловит
//! свой маленький HTTP-сервер. Токен обновления хранится на устройстве.
//! Ключи OAuth вшиваются при сборке (`GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET`):
//! кладовщик ничего не вводит и не ходит в Google Cloud Console. Для клиента типа
//! «Desktop» Google считает secret неконфиденциальным, он и так лежит в APK.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde_json::Value;
use sha2::{Digest, Sha256};

const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const UPLOAD_URL: &str = "https://www.googleapis.com/upload/drive/v3/files";
const FILES_URL: &str = "https://www.googleapis.com/drive/v3/files";
/// Читаем документ из Drive: только текст этикетки, ничего больше.
const SCOPE: &str = "https://www.googleapis.com/auth/drive.file";
const TIMEOUT: Duration = Duration::from_secs(30);
/// Порт возврата из браузера. Фиксированный, чтобы `http://127.0.0.1:8765` можно
/// было один раз добавить в разрешённые адреса клиента Google: со случайным портом
/// Google отвечает `redirect_uri_mismatch`, и страница в браузере висит.
const LOOPBACK_PORT: u16 = 8765;
const LOGIN_TIMEOUT: Duration = Duration::from_secs(180);

pub(crate) fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Результат входа: постоянный refresh-токен либо часовой токен доступа,
/// полученный у аккаунта телефона.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LoginOk {
    pub access: String,
    pub refresh: String,
    pub expires: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GoogleConfig {
    pub client_id: String,
    pub client_secret: String,
    /// OAuth-клиент типа Android: вход через аккаунт телефона без браузера.
    /// Регистрируется в Google Cloud с пакетом и SHA-1 подписи (AGENTS.md §0 п.10).
    pub android_client_id: String,
    pub refresh_token: String,
    /// Токен доступа, полученный у аккаунта телефона (без refresh-токена).
    pub access_token: String,
    /// Срок токена доступа, секунды Unix.
    pub access_expires: i64,
}

impl Default for GoogleConfig {
    /// Ключи из сборки: владелец задаёт их один раз, пользователь видит только
    /// кнопку «Войти в Google».
    fn default() -> Self {
        Self {
            client_id: option_env!("GOOGLE_CLIENT_ID").unwrap_or("").to_string(),
            client_secret: option_env!("GOOGLE_CLIENT_SECRET").unwrap_or("").to_string(),
            android_client_id: option_env!("GOOGLE_ANDROID_CLIENT_ID")
                .unwrap_or("")
                .to_string(),
            refresh_token: String::new(),
            access_token: String::new(),
            access_expires: 0,
        }
    }
}

impl GoogleConfig {
    /// Ключи браузерного входа (Desktop-клиент) введены.
    pub fn has_client(&self) -> bool {
        !self.client_id.trim().is_empty() && !self.client_secret.trim().is_empty()
    }

    /// Вход возможен: браузерный клиент, клиент Android или аккаунт телефона.
    /// На Android аккаунт есть почти всегда, и токен выдаёт он сам — вшитые
    /// ключи для этого не нужны.
    pub fn can_login(&self) -> bool {
        self.has_client() || !self.android_client_id.trim().is_empty() || cfg!(target_os = "android")
    }

    pub fn is_authorized(&self) -> bool {
        self.can_login()
            && (!self.refresh_token.trim().is_empty() || self.access_valid(now_secs()))
    }

    /// Токен доступа ещё жив (запас минута, чтобы не ловить отказ на границе).
    fn access_valid(&self, now: i64) -> bool {
        !self.access_token.trim().is_empty() && self.access_expires > now + 60
    }
}

fn b64url(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// Случайные байты из /dev/urandom; на Android он есть всегда.
fn random_bytes(n: usize) -> Result<Vec<u8>, String> {
    let mut buf = vec![0u8; n];
    let mut f = std::fs::File::open("/dev/urandom").map_err(|e| format!("нет источника случайности: {e}"))?;
    f.read_exact(&mut buf).map_err(|e| format!("нет случайности: {e}"))?;
    Ok(buf)
}

/// PKCE: verifier и его S256-вызов (RFC 7636 §4.2).
pub fn pkce_pair() -> Result<(String, String), String> {
    let verifier = b64url(&random_bytes(32)?);
    Ok((verifier.clone(), code_challenge(&verifier)))
}

pub fn code_challenge(verifier: &str) -> String {
    b64url(&Sha256::digest(verifier.as_bytes()))
}

/// Адрес страницы согласия. `redirect_uri` — loopback с выбранным портом.
pub fn auth_url(client_id: &str, redirect_uri: &str, challenge: &str, state: &str) -> String {
    format!(
        "{AUTH_URL}?response_type=code&client_id={}&redirect_uri={}&scope={}&code_challenge={}&code_challenge_method=S256&state={}&access_type=offline&prompt=consent",
        url_encode(client_id),
        url_encode(redirect_uri),
        url_encode(SCOPE),
        url_encode(challenge),
        url_encode(state)
    )
}

/// Слушатель возврата из браузера: сначала постоянный порт (он прописан у Google),
/// затем любой свободный — для клиента типа «Desktop» Google разрешает любой порт.
fn bind_loopback() -> std::io::Result<TcpListener> {
    TcpListener::bind(("127.0.0.1", LOOPBACK_PORT))
        .or_else(|_| TcpListener::bind("127.0.0.1:0"))
}

/// Ответить браузеру на одно соединение. Chrome открывает предподключения без
/// запроса: если читать их с большим таймаутом в общем цикле, настоящий redirect
/// ждёт десятки секунд, и страница «висит». Поэтому каждое соединение — свой
/// поток и короткий таймаут. `None` — это был не ответ Google (favicon и т.п.).
fn answer_browser(
    mut stream: std::net::TcpStream,
    state: &str,
    verifier: &str,
    redirect: &str,
) -> Option<Result<(), String>> {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(700)));
    let mut buf = [0u8; 4096];
    let n = stream.read(&mut buf).unwrap_or(0);
    let req = String::from_utf8_lossy(&buf[..n]).into_owned();
    let query = req
        .split_whitespace()
        .nth(1)
        .and_then(|p| p.split_once('?').map(|(_, q)| q.to_string()))
        .unwrap_or_default();
    if !has_redirect_params(&query) {
        let _ = stream.write_all(
            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
        return None;
    }
    let (landing, accepted) = accept_redirect(&query, state, verifier, redirect);
    // Страница уходит сразу: браузер не ждёт обмена, обмен идёт в приложении.
    let page = landing_page(landing);
    let resp = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
        page.len()
    );
    let _ = stream.write_all(resp.as_bytes());
    let _ = stream.flush();
    Some(accepted)
}

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn decode_url(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                match u8::from_str_radix(hex, 16) {
                    Ok(v) => {
                        out.push(v);
                        i += 3;
                    }
                    Err(_) => {
                        out.push(bytes[i]);
                        i += 1;
                    }
                }
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Ответ Google приходит с `code` или `error`; всё остальное (favicon, служебные
/// запросы браузера) ответом не является и вход прерывать не должно.
pub fn has_redirect_params(query: &str) -> bool {
    query.split('&').any(|pair| {
        matches!(pair.split_once('=').map(|(k, _)| k), Some("code") | Some("error"))
    })
}

/// Разбор строки запроса redirect: `code` и `state`, либо текст ошибки Google.
pub fn parse_redirect(query: &str) -> Result<(String, String), String> {
    let mut code = None;
    let mut state = None;
    let mut error = None;
    for pair in query.split('&') {
        let mut kv = pair.splitn(2, '=');
        let k = kv.next().unwrap_or("");
        let v = decode_url(kv.next().unwrap_or(""));
        match k {
            "code" => code = Some(v),
            "state" => state = Some(v),
            "error" => error = Some(v),
            _ => {}
        }
    }
    if let Some(e) = error {
        return Err(format!("Google отказал во входе: {e}"));
    }
    match (code, state) {
        (Some(c), Some(s)) if !c.is_empty() => Ok((c, s)),
        _ => Err("Google не вернул код авторизации".to_string()),
    }
}

/// Что показать браузеру после возврата из Google.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Landing {
    /// Код принят, вход завершается в приложении.
    Return,
    /// Google отказал или ответ не сошёлся: код не принят.
    Cancelled,
}

/// Страница для браузера после возврата из Google. Она открывается по
/// `127.0.0.1`, а без `<meta name="viewport">` телефон рисует её в масштабе
/// 980 px: текст 16 px превращается в 4–5 px и не читается. Размеры заданы
/// явно, тема совпадает с приложением.
pub fn landing_page(landing: Landing) -> String {
    let (title, body) = match landing {
        Landing::Return => (
            "Код принят",
            "Вернитесь в «Нейрогрузчик» — вход завершится там.",
        ),
        Landing::Cancelled => (
            "Вход отменён",
            "Вернитесь в «Нейрогрузчик» и попробуйте ещё раз.",
        ),
    };
    format!(
        "<!doctype html><html lang=\"ru\"><head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
<title>{title}</title><style>\
html,body{{margin:0;min-height:100%;background:#0F2235;color:#F4F7FA;\
font-family:system-ui,-apple-system,sans-serif}}\
main{{min-height:100vh;display:flex;flex-direction:column;justify-content:center;padding:28px}}\
h1{{margin:0 0 14px;font-size:30px;line-height:1.2;color:#F2C14E}}\
p{{margin:0 0 10px;font-size:20px;line-height:1.45}}\
small{{font-size:16px;color:#A9C0D8}}\
</style></head><body><main><h1>{title}</h1><p>{body}</p>\
<small>Эту вкладку можно закрыть.</small></main>\
<script>setTimeout(function(){{window.close()}},1500)</script></body></html>"
    )
}

/// Текст сетевой ошибки без адресов и не длиннее 80 символов: в интерфейсе
/// под него отведено три строки по 14 px, ссылка там не помещается и не нужна.
pub fn tidy_error(raw: &str) -> String {
    let mut out = String::new();
    for word in raw.split_whitespace() {
        if word.contains("://") {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    let cut: String = out.chars().take(80).collect();
    let cut = cut.trim_matches(|c: char| c == ':' || c == ',' || c == '.').to_string();
    if cut.is_empty() {
        "нет ответа".to_string()
    } else {
        cut
    }
}

/// Ошибка входа словами кладовщика: без кодов и адресов, короче 120 символов —
/// столько влезает в три строки на экране входа.
pub fn short_login_error(raw: &str) -> String {
    let low = raw.to_lowercase();
    if low.contains("не завершён за") {
        return "Вход не завершён: прошло больше 3 минут. Попробуйте ещё раз.".to_string();
    }
    if low.contains("не совпал по state") {
        return "Ответ Google не совпал с запросом. Войдите ещё раз.".to_string();
    }
    if low.contains("нет связи") {
        return format!("Нет связи с Google. Проверьте интернет. ({})", tidy_error(raw));
    }
    let cut: String = raw.chars().take(120).collect();
    tidy_error(&cut)
}

fn post_form(url: &str, fields: &[(&str, &str)]) -> Result<Value, String> {
    let body = fields
        .iter()
        .map(|(k, v)| format!("{}={}", url_encode(k), url_encode(v)))
        .collect::<Vec<_>>()
        .join("&");
    let agent = ureq::AgentBuilder::new().timeout(TIMEOUT).build();
    let resp = agent
        .post(url)
        .set("Content-Type", "application/x-www-form-urlencoded")
        .send_bytes(body.as_bytes());
    let text = match resp {
        Ok(r) => r.into_string().map_err(|e| format!("ответ Google не прочитан: {e}"))?,
        Err(ureq::Error::Status(_, r)) => {
            let t = r.into_string().unwrap_or_default();
            return Err(format!("Google отказал: {}", token_error(&t)));
        }
        Err(e) => return Err(format!("нет связи с Google: {}", tidy_error(&e.to_string()))),
    };
    serde_json::from_str(&text).map_err(|e| format!("ответ Google не JSON: {e}"))
}

fn token_error(body: &str) -> String {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| {
            let d = v.get("error_description").and_then(Value::as_str);
            let e = v.get("error").and_then(Value::as_str);
            d.or(e).map(str::to_string)
        })
        .unwrap_or_else(|| body.chars().take(120).collect())
}

/// Повтор обмена кода: только когда ответа не было вовсе. Если Google уже
/// принял код, второй запрос получит `invalid_grant` и запутает пользователя.
pub fn should_retry_exchange(err: &str, attempt: usize) -> bool {
    attempt == 0 && err.starts_with("нет связи")
}

/// Обмен кода авторизации на токены. Возвращает (access, refresh).
pub fn exchange_code(
    cfg: &GoogleConfig,
    code: &str,
    verifier: &str,
    redirect_uri: &str,
) -> Result<(String, String), String> {
    let mut attempt = 0;
    let mut last;
    loop {
        last = exchange_once(cfg, code, verifier, redirect_uri);
        match &last {
            Err(e) if should_retry_exchange(e, attempt) => {
                attempt += 1;
                std::thread::sleep(Duration::from_millis(600));
            }
            _ => return last,
        }
    }
}

fn exchange_once(
    cfg: &GoogleConfig,
    code: &str,
    verifier: &str,
    redirect_uri: &str,
) -> Result<(String, String), String> {
    let v = post_form(
        TOKEN_URL,
        &[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("client_id", cfg.client_id.trim()),
            ("client_secret", cfg.client_secret.trim()),
            ("redirect_uri", redirect_uri),
            ("code_verifier", verifier),
        ],
    )?;
    let access = v
        .get("access_token")
        .and_then(Value::as_str)
        .ok_or_else(|| "Google не вернул access_token".to_string())?;
    let refresh = v.get("refresh_token").and_then(Value::as_str).unwrap_or("");
    Ok((access.to_string(), refresh.to_string()))
}

/// Действующий access_token: сохранённый у аккаунта телефона или новый по refresh.
/// Токен с аккаунта телефона (без браузера): живёт около часа.
pub fn phone_token() -> Result<AccessToken, String> {
    crate::android_glue::google_silent_token(SCOPE).map(|value| AccessToken {
        value,
        expires: now_secs() + 3300,
    })
}

/// Токен доступа и его срок: срок нужен, чтобы сохранить обновлённый токен и
/// не ходить за новым на каждый кадр.
#[derive(Clone, Debug, PartialEq)]
pub struct AccessToken {
    pub value: String,
    pub expires: i64,
}

/// Токен доступа: живой из конфига либо новый по refresh-токену.
pub fn token(cfg: &GoogleConfig) -> Result<AccessToken, String> {
    if cfg.access_valid(now_secs()) {
        return Ok(AccessToken {
            value: cfg.access_token.trim().to_string(),
            expires: cfg.access_expires,
        });
    }
    if cfg.refresh_token.trim().is_empty() {
        return Err("вход в Google истёк, войдите снова".to_string());
    }
    let v = post_form(
        TOKEN_URL,
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", cfg.refresh_token.trim()),
            ("client_id", cfg.client_id.trim()),
            ("client_secret", cfg.client_secret.trim()),
        ],
    )?;
    let value = v
        .get("access_token")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| "Google не вернул access_token".to_string())?;
    let ttl = v.get("expires_in").and_then(Value::as_i64).unwrap_or(3300);
    Ok(AccessToken {
        value,
        expires: now_secs() + ttl,
    })
}

/// Совместимость: только значение токена.
pub fn access_token(cfg: &GoogleConfig) -> Result<String, String> {
    token(cfg).map(|t| t.value)
}

fn multipart_body(boundary: &str, jpeg: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(jpeg.len() + 512);
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(b"Content-Type: application/json; charset=UTF-8\r\n\r\n");
    body.extend_from_slice(b"{\"name\":\"label\",\"mimeType\":\"application/vnd.google-apps.document\"}\r\n");
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(b"Content-Type: image/jpeg\r\n\r\n");
    body.extend_from_slice(jpeg);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body
}

fn upload_document(token: &str, jpeg: &[u8]) -> Result<String, String> {
    let boundary = "neurogruzchik-drive-boundary";
    let body = multipart_body(boundary, jpeg);
    let agent = ureq::AgentBuilder::new().timeout(TIMEOUT).build();
    let resp = agent
        .post(&format!("{UPLOAD_URL}?uploadType=multipart&fields=id"))
        .set("Authorization", &format!("Bearer {token}"))
        .set(
            "Content-Type",
            &format!("multipart/related; boundary={boundary}"),
        )
        .send_bytes(&body);
    let text = match resp {
        Ok(r) => r.into_string().map_err(|e| format!("ответ Drive не прочитан: {e}"))?,
        Err(ureq::Error::Status(_, r)) => {
            let t = r.into_string().unwrap_or_default();
            return Err(format!("Drive не принял файл: {}", token_error(&t)));
        }
        Err(e) => return Err(format!("Drive недоступен: {e}")),
    };
    serde_json::from_str::<Value>(&text)
        .ok()
        .and_then(|v| v.get("id").and_then(Value::as_str).map(str::to_string))
        .ok_or_else(|| "Drive не вернул id файла".to_string())
}

fn export_text(token: &str, id: &str) -> Result<String, String> {
    let agent = ureq::AgentBuilder::new().timeout(TIMEOUT).build();
    agent
        .get(&format!("{FILES_URL}/{id}/export?mimeType=text%2Fplain"))
        .set("Authorization", &format!("Bearer {token}"))
        .call()
        .map_err(|e| format!("Drive не отдал текст: {e}"))?
        .into_string()
        .map_err(|e| format!("текст Drive не прочитан: {e}"))
}

fn delete_file(token: &str, id: &str) {
    let agent = ureq::AgentBuilder::new().timeout(TIMEOUT).build();
    let _ = agent
        .delete(&format!("{FILES_URL}/{id}"))
        .set("Authorization", &format!("Bearer {token}"))
        .call();
}

/// Строки этикетки из текста Google Документа. Пустой вектор — «не прочли».
pub fn lines_from_text(text: &str) -> Vec<String> {
    text.lines()
        .map(|l| l.trim_end_matches('\r').trim().to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

/// Распознать этикетку через Drive: загрузить, выгрузить текст, удалить файл.
/// Ошибка означает «Google не помог»: вызывающий оставляет локальный результат.
pub fn recognize(cfg: &GoogleConfig, jpeg: &[u8]) -> Result<Vec<String>, String> {
    let token = access_token(cfg)?;
    recognize_with(cfg, &token, jpeg)
}

/// Распознать готовым токеном: вызывающий сам решает, когда его обновлять.
pub fn recognize_with(cfg: &GoogleConfig, token: &str, jpeg: &[u8]) -> Result<Vec<String>, String> {
    if !cfg.is_authorized() {
        return Err("нет входа в Google".to_string());
    }
    let id = upload_document(token, jpeg)?;
    let text = export_text(token, &id);
    delete_file(token, &id);
    let lines = lines_from_text(&text?);
    if lines.is_empty() {
        return Err("Google не нашёл текста на этикетке".to_string());
    }
    Ok(lines)
}

/// Результат фонового входа: забирает тот, кто обновляет интерфейс (таймер).
/// Код авторизации, принятый браузером и ждущий обмена на токен.
struct PendingCode {
    code: String,
    verifier: String,
    redirect: String,
    at: Instant,
}

static PENDING: std::sync::Mutex<Option<PendingCode>> = std::sync::Mutex::new(None);
/// Обмен кода идёт прямо сейчас: второй запуск не нужен.
static EXCHANGING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Приложение на переднем плане. В фоне Android режет сеть, и обмен кода
/// падал с «нет связи»; поэтому обмен ждёт возврата пользователя.
static FOREGROUND: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
/// Код Google живёт 10 минут; в очереди держим меньше, чтобы не менять
/// «просрочен» на невнятное `invalid_grant`.
const PENDING_TTL: Duration = Duration::from_secs(540);

static LOGIN_RESULT: std::sync::Mutex<Option<Result<LoginOk, String>>> =
    std::sync::Mutex::new(None);
static LOGIN_BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Начать вход в фоне: браузер откроется, интерфейс не замирает.
pub fn start_login(cfg: GoogleConfig) {
    if LOGIN_BUSY.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    reset_login_state();
    std::thread::spawn(move || {
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| login_phase1(&cfg)));
        match r {
            Ok(Ok(Some(ok))) => {
                store_result(Ok(ok));
                LOGIN_BUSY.store(false, std::sync::atomic::Ordering::SeqCst);
            }
            // Код принят: обмен пойдёт на переднем плане, занятость не снимаем.
            Ok(Ok(None)) => {}
            Ok(Err(e)) => {
                store_result(Err(e));
                LOGIN_BUSY.store(false, std::sync::atomic::Ordering::SeqCst);
            }
            Err(_) => {
                store_result(Err("вход в Google прерван".to_string()));
                LOGIN_BUSY.store(false, std::sync::atomic::Ordering::SeqCst);
            }
        }
    });
}

/// Новая попытка входа начинается с чистого листа: итог прошлой и непринятый
/// код из прошлой попытки не должны попасть в новый обмен.
fn reset_login_state() {
    if let Ok(mut slot) = LOGIN_RESULT.lock() {
        *slot = None;
    }
    if let Ok(mut slot) = PENDING.lock() {
        *slot = None;
    }
}

fn store_result(r: Result<LoginOk, String>) {
    if let Ok(mut slot) = LOGIN_RESULT.lock() {
        *slot = Some(r);
    }
}

/// Код в очереди дольше срока Google не обмениваем: получили бы `invalid_grant`.
fn expired(age: Duration) -> bool {
    age > PENDING_TTL
}

/// Обмен принятого кода на токен. Вызывается из таймера интерфейса: пока
/// приложение в фоне, код лежит в очереди и никуда не уходит.
pub fn exchange_when_ready(cfg: &GoogleConfig) {
    if !is_foreground() || EXCHANGING.load(std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let pending = PENDING.lock().ok().and_then(|mut s| s.take());
    let Some(p) = pending else { return };
    if expired(p.at.elapsed()) {
        store_result(Err("вход в Google просрочен: код живёт 10 минут".to_string()));
        LOGIN_BUSY.store(false, std::sync::atomic::Ordering::SeqCst);
        return;
    }
    EXCHANGING.store(true, std::sync::atomic::Ordering::SeqCst);
    // Обмен — часть входа: пока он идёт, второй вход не начинаем.
    LOGIN_BUSY.store(true, std::sync::atomic::Ordering::SeqCst);
    let cfg = cfg.clone();
    std::thread::spawn(move || {
        let _guard = ExchangeGuard;
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            exchange_code(&cfg, &p.code, &p.verifier, &p.redirect)
        }))
        .unwrap_or_else(|_| Err("обмен кода прерван".to_string()))
        .and_then(|(access, refresh)| {
            if access.is_empty() && refresh.is_empty() {
                Err("Google не выдал токен".to_string())
            } else {
                Ok(LoginOk {
                    access,
                    refresh,
                    expires: now_secs() + 3300,
                })
            }
        });
        store_result(res);
    });
}

/// Флаги обмена снимаются и при панике: иначе кнопка навсегда осталась бы
/// «Вход в Google…», как было до 0.10.8.
struct ExchangeGuard;

impl Drop for ExchangeGuard {
    fn drop(&mut self) {
        EXCHANGING.store(false, std::sync::atomic::Ordering::SeqCst);
        LOGIN_BUSY.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Итог входа для таймера интерфейса: сначала пробуем обменять принятый код.
pub fn poll_login(cfg: &GoogleConfig) -> Option<Result<LoginOk, String>> {
    exchange_when_ready(cfg);
    take_login_result()
}

/// Передний план: Android сообщает о `Resume`/`Pause` через слушатель событий.
pub fn set_foreground(on: bool) {
    FOREGROUND.store(on, std::sync::atomic::Ordering::SeqCst);
}

pub fn is_foreground() -> bool {
    FOREGROUND.load(std::sync::atomic::Ordering::SeqCst)
}

pub fn login_busy() -> bool {
    LOGIN_BUSY.load(std::sync::atomic::Ordering::SeqCst)
}

pub fn take_login_result() -> Option<Result<LoginOk, String>> {
    LOGIN_RESULT.lock().ok().and_then(|mut s| s.take())
}

/// Один вход: аккаунт телефона либо браузер с локальным приёмом redirect.
/// Возвращает токены (`LoginOk`), а не только refresh-токен.
/// Разбор ответа браузера: проверка `state` и постановка кода в очередь.
/// Возвращает, что показать браузеру, и итог приёма кода.
pub fn accept_redirect(
    query: &str,
    state: &str,
    verifier: &str,
    redirect: &str,
) -> (Landing, Result<(), String>) {
    match parse_redirect(query) {
        Err(e) => (Landing::Cancelled, Err(e)),
        Ok((_, got)) if got != state => (
            Landing::Cancelled,
            Err("ответ Google не совпал по state".to_string()),
        ),
        Ok((code, _)) => {
            let stored = PENDING
                .lock()
                .map(|mut slot| {
                    *slot = Some(PendingCode {
                        code,
                        verifier: verifier.to_string(),
                        redirect: redirect.to_string(),
                        at: Instant::now(),
                    });
                })
                .is_ok();
            if stored {
                (Landing::Return, Ok(()))
            } else {
                (Landing::Cancelled, Err("очередь входа занята".to_string()))
            }
        }
    }
}

/// Сколько раз ждём окно согласия Google: три попытки — человек успевает нажать
/// «Разрешить», а зависший вход не тянется бесконечно.
pub(crate) fn consent_retry(shown: u32) -> bool {
    shown < 3
}

/// Вход по аккаунту телефона: не больше трёх окон согласия, потом сдаёмся и
/// уходим в браузер. `ask` — одна попытка получить токен, `wait` — ожидание
/// возврата из окна согласия.
fn phone_login(
    ask: impl Fn() -> crate::android_glue::AccountToken,
    wait: impl Fn() -> bool,
) -> Result<Option<String>, String> {
    let mut consents = 0u32;
    loop {
        if !consent_retry(consents) {
            return Ok(None);
        }
        match ask() {
            crate::android_glue::AccountToken::Token(token) => return Ok(Some(token)),
            // Google показал своё окно согласия: ждём возврата и повторяем.
            crate::android_glue::AccountToken::Consent => {
                consents += 1;
                if !wait() {
                    return Err("окно согласия Google не закрылось за 3 минуты".to_string());
                }
            }
            crate::android_glue::AccountToken::Failed(_) => return Ok(None),
        }
    }
}

/// Ждать возврата в приложение после окна согласия: сначала уход в фон,
/// затем возврат. `false` — не дождались за отведённое время.
fn wait_for_return(budget: Duration) -> bool {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(5) {
        if !is_foreground() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    while started.elapsed() < budget {
        if is_foreground() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

/// Первая фаза входа: токен аккаунта телефона либо приём кода из браузера.
/// `Ok(None)` — код принят и ждёт обмена на переднем плане (`poll_login`).
fn login_phase1(cfg: &GoogleConfig) -> Result<Option<LoginOk>, String> {
    if !cfg.can_login() {
        return Err("вход в Google не настроен в этой сборке".to_string());
    }
    // Уже вошли: повторный вход не нужен.
    if cfg.is_authorized() {
        return Ok(Some(LoginOk {
            access: cfg.access_token.trim().to_string(),
            refresh: cfg.refresh_token.trim().to_string(),
            expires: cfg.access_expires,
        }));
    }
    // Аккаунт телефона — первый способ: ни браузера, ни ввода пароля, ни
    // локального порта. Клиент типа Android для этого не нужен: токен выдаёт
    // аккаунт, который уже добавлен на телефоне.
    match phone_login(
        || crate::android_glue::google_account_token(SCOPE),
        || wait_for_return(LOGIN_TIMEOUT),
    ) {
        Ok(Some(access)) => {
            return Ok(Some(LoginOk {
                access,
                refresh: String::new(),
                expires: now_secs() + 3300,
            }))
        }
        Ok(None) => {}
        Err(e) => return Err(e),
    }
    // Браузер — последнее средство, и без вшитых ключей он бесполезен: честно
    // говорим об этом, а не открываем пустую страницу и не ждём три минуты.
    if !cfg.has_client() {
        return Err(
            "браузерный вход не собран: нужны ключи GOOGLE_CLIENT_ID и GOOGLE_CLIENT_SECRET"
                .to_string(),
        );
    }
    let listener = bind_loopback()
        .map_err(|e| format!("нет локального порта для возврата из браузера: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("адрес не получен: {e}"))?
        .port();
    let redirect = format!("http://127.0.0.1:{port}");
    let (verifier, challenge) = pkce_pair()?;
    let state = b64url(&random_bytes(16)?);
    let url = auth_url(cfg.client_id.trim(), &redirect, &challenge, &state);
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("слушатель не настроен: {e}"))?;
    crate::android_glue::open_url(&url);

    let (tx, rx) = std::sync::mpsc::channel::<Result<(), String>>();
    let started = Instant::now();
    loop {
        if started.elapsed() > LOGIN_TIMEOUT {
            return Err("вход в Google не завершён за 3 минуты".to_string());
        }
        match listener.accept() {
            Ok((stream, _)) => {
                let tx = tx.clone();
                let state = state.clone();
                let verifier = verifier.clone();
                let redirect = redirect.clone();
                std::thread::spawn(move || {
                    if let Some(res) = answer_browser(stream, &state, &verifier, &redirect) {
                        let _ = tx.send(res);
                    }
                });
            }
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(e) => return Err(format!("приём ответа Google не удался: {e}")),
        }
        match rx.try_recv() {
            Ok(Ok(())) => {
                // Код принят: приложение само выходит на передний план, иначе
                // человек остаётся в браузере и не понимает, что вход прошёл.
                crate::android_glue::bring_to_front();
                return Ok(None);
            }
            Ok(Err(e)) => return Err(e),
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                std::thread::sleep(Duration::from_millis(60));
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                return Err("приём ответа Google прерван".to_string())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_matches_rfc7636_example() {
        // RFC 7636, Appendix B.
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert_eq!(
            code_challenge(verifier),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn android_only_build_can_log_in() {
        let mut cfg = GoogleConfig {
            android_client_id: "783979878834-l60mt8f92.apps.googleusercontent.com".into(),
            access_token: "ya29.phone".into(),
            access_expires: now_secs() + 1800,
            ..GoogleConfig::default()
        };
        assert!(!cfg.has_client(), "браузерных ключей нет");
        assert!(cfg.can_login(), "клиент Android даёт право на вход");
        assert!(cfg.is_authorized(), "токен телефона считается входом");
        cfg.access_expires = now_secs() - 1;
        assert!(!cfg.is_authorized());
        let none = GoogleConfig::default();
        assert!(!none.can_login(), "без ключей вход невозможен");
    }

    #[test]
    fn redirect_params_are_matched_by_name() {
        assert!(has_redirect_params("code=4/abc&state=xyz"), "ответ Google");
        assert!(has_redirect_params("error=access_denied"), "отказ Google");
        assert!(!has_redirect_params("encode=x"), "чужая подстрока — не ответ");
        assert!(!has_redirect_params("favicon.ico"), "служебный запрос браузера");
    }

    #[test]
    fn live_access_token_is_reused_without_network() {
        let now = now_secs();
        let cfg = GoogleConfig {
            client_id: "id".into(),
            client_secret: "sec".into(),
            access_token: "ya29.live".into(),
            access_expires: now + 1800,
            ..GoogleConfig::default()
        };
        let t = token(&cfg).expect("живой токен берётся из конфига");
        assert_eq!(t.value, "ya29.live");
        assert_eq!(t.expires, now + 1800, "срок нужен, чтобы сохранить токен");
    }

    #[test]
    fn expired_token_without_refresh_asks_to_login() {
        let cfg = GoogleConfig {
            client_id: "id".into(),
            client_secret: "sec".into(),
            access_token: "ya29.old".into(),
            access_expires: now_secs() - 10,
            ..GoogleConfig::default()
        };
        let err = token(&cfg).expect_err("без refresh токен не обновить");
        assert!(err.contains("войдите снова"), "нет подсказки: {err}");
    }

    #[test]
    fn access_token_from_phone_counts_as_authorized() {
        let now = now_secs();
        let mut cfg = GoogleConfig {
            client_id: "id".into(),
            client_secret: "sec".into(),
            ..GoogleConfig::default()
        };
        assert!(!cfg.is_authorized(), "без токенов вход не выполнен");
        cfg.access_token = "ya29.token".into();
        cfg.access_expires = now + 3600;
        assert!(cfg.is_authorized(), "часовой токен телефона должен считаться входом");
        cfg.access_expires = now - 1;
        assert!(!cfg.is_authorized(), "истёкший токен входом не считается");
    }

    /// Без разрешения INTERNET нельзя открыть локальный порт: вход падал
    /// с «нет локального порта» прямо на телефоне.
    #[test]
    fn manifest_allows_network_and_accounts() {
        let toml = include_str!("../Cargo.toml");
        for perm in [
            "android.permission.INTERNET",
            "android.permission.ACCESS_NETWORK_STATE",
            "android.permission.GET_ACCOUNTS",
        ] {
            let exact = format!("name = \"{perm}\"");
            assert!(toml.contains(&exact), "в манифесте нет {perm}");
        }
    }

    #[test]
    fn auth_url_has_pkce_and_offline() {
        let url = auth_url("id.apps.googleusercontent.com", "http://127.0.0.1:8080", "CH", "st");
        assert!(url.starts_with(AUTH_URL));
        assert!(url.contains("code_challenge=CH"));
        assert!(url.contains("code_challenge_method=S256"));
        assert!(url.contains("access_type=offline"));
        assert!(url.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A8080"));
        assert!(url.contains("scope=https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fdrive.file"));
    }

    #[test]
    fn landing_page_is_readable_on_phone() {
        let page = landing_page(Landing::Return);
        assert!(page.contains("name=\"viewport\""), "без viewport телефон рисует 4-5 px");
        assert!(page.contains("width=device-width"), "масштаб не привязан к экрану");
        assert!(page.contains("charset=\"utf-8\""), "кириллица без кодировки");
        assert!(page.contains("font-size:30px"), "заголовок меньше 30 px не читается");
        assert!(page.contains("font-size:20px"), "текст меньше 20 px не читается");
        assert!(page.contains("Вернитесь в «Нейрогрузчик»"), "нет указания вернуться");
        assert!(page.len() < 2000, "страница {} байт — лишний вес для одного экрана", page.len());
        assert!(!page.contains("127.0.0.1"), "адрес в тексте страницы не нужен");
        let cancelled = landing_page(Landing::Cancelled);
        assert!(cancelled.contains("Вход отменён"), "отказ не отличается от приёма кода");
        assert!(!cancelled.contains("Код принят"), "приём и отказ перепутаны");
    }

    /// Тесты, трогающие общее состояние входа, идут по очереди.
    static LOGIN_STATE: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn exchange_flags_are_cleared_on_panic() {
        let _lock = LOGIN_STATE.lock().unwrap_or_else(|e| e.into_inner());
        EXCHANGING.store(true, std::sync::atomic::Ordering::SeqCst);
        LOGIN_BUSY.store(true, std::sync::atomic::Ordering::SeqCst);
        let r = std::panic::catch_unwind(|| {
            let _guard = ExchangeGuard;
            panic!("сбой обмена");
        });
        assert!(r.is_err(), "паника должна дойти до catch_unwind");
        assert!(
            !EXCHANGING.load(std::sync::atomic::Ordering::SeqCst),
            "обмен навсегда остался «идёт»"
        );
        assert!(!login_busy(), "кнопка навсегда осталась «Вход в Google…»");
    }

    #[test]
    fn new_attempt_drops_code_from_previous_one() {
        let _lock = LOGIN_STATE.lock().unwrap_or_else(|e| e.into_inner());
        let (_, r) = accept_redirect("code=old&state=S", "S", "V", "http://127.0.0.1:1");
        assert!(r.is_ok());
        assert!(is_pending(), "код не встал в очередь");
        reset_login_state();
        assert!(!is_pending(), "код прошлой попытки уйдёт в новый обмен");
    }

    #[test]
    fn redirect_queues_code_and_waits_for_foreground() {
        // Один тест на общее состояние очереди: параллельные тесты мешали бы друг другу.
        let _lock = LOGIN_STATE.lock().unwrap_or_else(|e| e.into_inner());
        let redirect = "http://127.0.0.1:1";
        let (landing, r) = accept_redirect("error=access_denied&state=S", "S", "V", redirect);
        assert_eq!(landing, Landing::Cancelled, "отказ Google — не «код принят»");
        assert!(r.is_err());

        let (landing, r) = accept_redirect("code=abc&state=WRONG", "S", "V", redirect);
        assert_eq!(landing, Landing::Cancelled, "чужой state не принимаем");
        assert!(r.is_err());

        let (landing, r) = accept_redirect("code=abc&state=S", "S", "V", redirect);
        assert_eq!(landing, Landing::Return, "код принят — зовём вернуться");
        assert!(r.is_ok());

        // В фоне код остаётся в очереди: сеть там режется.
        set_foreground(false);
        exchange_when_ready(&GoogleConfig::default());
        assert!(is_pending(), "в фоне код не должен уходить в обмен");
        set_foreground(true);
        // На переднем плане обмен забирает код из очереди.
        exchange_when_ready(&GoogleConfig::default());
        assert!(!is_pending(), "код не забран из очереди");
        // Обмен ушёл в сеть с пустым клиентом: дождёмся его итога, чтобы не
        // оставить занятость входа висеть для других тестов.
        for _ in 0..100 {
            if !login_busy() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(!login_busy(), "занятость входа не снята после обмена");
        let _ = take_login_result();
    }

    #[test]
    fn accepted_code_keeps_login_busy_until_exchange() {
        let keep = format!("Ok(Ok({})) => {{}}", "None");
        assert!(
            include_str!("google_ocr.rs").contains(&keep),
            "занятость входа снимается сразу после приёма кода, до обмена"
        );
    }

    #[test]
    fn consent_window_is_waited_but_not_forever() {
        assert!(consent_retry(0), "первое окно согласия ждём");
        assert!(consent_retry(2), "третья попытка ещё разрешена");
        assert!(!consent_retry(3), "дальше вход не тянем");
    }

    fn consent_outcomes(times: usize) -> (impl Fn() -> crate::android_glue::AccountToken, std::rc::Rc<std::cell::Cell<usize>>) {
        let calls = std::rc::Rc::new(std::cell::Cell::new(0usize));
        let seen = calls.clone();
        let ask = move || {
            seen.set(seen.get() + 1);
            if seen.get() <= times {
                crate::android_glue::AccountToken::Consent
            } else {
                crate::android_glue::AccountToken::Failed("нет аккаунта".into())
            }
        };
        (ask, calls)
    }

    #[test]
    fn phone_login_shows_at_most_three_consent_windows() {
        let (ask, calls) = consent_outcomes(usize::MAX);
        let got = phone_login(ask, || true).expect("ожидание возврата не падает");
        assert!(got.is_none(), "токена нет — уходим в браузер");
        assert_eq!(calls.get(), 3, "окон согласия должно быть ровно три, не четыре");
    }

    #[test]
    fn phone_login_takes_token_without_consent() {
        let got = phone_login(
            || crate::android_glue::AccountToken::Token("ya29.phone".into()),
            || panic!("окно согласия не нужно"),
        )
        .expect("вход не падает");
        assert_eq!(got.as_deref(), Some("ya29.phone"));
    }

    #[test]
    fn phone_login_gives_up_without_account() {
        let (ask, calls) = consent_outcomes(0);
        assert!(phone_login(ask, || true).unwrap().is_none());
        assert_eq!(calls.get(), 1, "без аккаунта повторять нечего");
    }

    #[test]
    fn phone_login_reports_unclosed_consent_window() {
        let (ask, _) = consent_outcomes(usize::MAX);
        let err = phone_login(ask, || false).expect_err("окно не закрылось");
        assert!(err.contains("окно согласия"), "ошибка: {err}");
    }

    /// Сборка без ключей `GOOGLE_*`: браузер не открываем, а говорим причину.
    #[test]
    fn browser_login_needs_baked_keys() {
        // Клиент Android есть (вход разрешён), а браузерных ключей нет.
        let cfg = GoogleConfig {
            android_client_id: "783979878834-l60mt8f92.apps.googleusercontent.com".into(),
            ..GoogleConfig::default()
        };
        let err = login_phase1(&cfg).expect_err("браузер без ключей");
        assert!(err.contains("нужны ключи"), "нет причины: {err}");
        assert!(err.contains("GOOGLE_CLIENT_ID"), "нет имени ключа: {err}");
    }

    #[test]
    fn phone_account_is_tried_before_the_browser() {
        let src = include_str!("google_ocr.rs");
        let attempt = src.find("phone_login(").expect("нет входа по аккаунту телефона");
        let browser = src
            .find("let listener = bind_loopback()")
            .expect("нет локального порта браузера");
        assert!(attempt < browser, "аккаунт телефона должен идти до браузера");
        assert!(
            !src.contains("if !cfg.android_client_id.trim().is_empty() {\n        if let Ok(token)"),
            "вход по аккаунту не должен зависеть от вшитого клиента Android"
        );
    }

    /// Настоящий обмен по loopback: браузер получает страницу целиком и сразу,
    /// иначе вкладка «висит» на загрузке, а человек не понимает, что делать.
    #[test]
    fn browser_gets_page_and_code_is_queued() {
        let _lock = LOGIN_STATE.lock().unwrap_or_else(|e| e.into_inner());
        reset_login_state();
        let listener = TcpListener::bind("127.0.0.1:0").expect("порт для теста");
        let port = listener.local_addr().expect("адрес").port();
        let redirect = format!("http://127.0.0.1:{port}");
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().expect("соединение браузера");
            answer_browser(stream, "S", "V", &redirect)
        });
        let mut client = std::net::TcpStream::connect(("127.0.0.1", port)).expect("соединение");
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("таймаут чтения");
        client
            .write_all(b"GET /?code=4%2Fabc&state=S HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .expect("запрос");
        let mut resp = String::new();
        client.read_to_string(&mut resp).expect("ответ сервера");
        let got = server.join().expect("поток сервера").expect("ответ Google распознан");
        assert!(got.is_ok(), "код не принят: {got:?}");
        assert!(resp.starts_with("HTTP/1.1 200"), "браузер не получил страницу: {resp}");
        assert!(resp.contains("Код принят"), "нет текста для человека: {resp}");
        assert!(resp.contains("Content-Length:"), "нет длины — вкладка ждёт конца: {resp}");
        assert!(is_pending(), "код не встал в очередь на обмен");
        reset_login_state();
    }

    /// Предподключение Chrome без запроса не должно считаться ответом Google.
    #[test]
    fn stray_connection_is_answered_and_ignored() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("порт для теста");
        let port = listener.local_addr().expect("адрес").port();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().expect("соединение");
            answer_browser(stream, "S", "V", "http://127.0.0.1:1")
        });
        let mut client = std::net::TcpStream::connect(("127.0.0.1", port)).expect("соединение");
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("таймаут чтения");
        client
            .write_all(b"GET /favicon.ico HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .expect("запрос");
        let mut resp = String::new();
        client.read_to_string(&mut resp).expect("ответ сервера");
        assert!(
            server.join().expect("поток сервера").is_none(),
            "служебный запрос принят за ответ Google"
        );
        assert!(resp.starts_with("HTTP/1.1 404"), "служебный запрос не закрыт: {resp}");
    }

    /// После принятого кода приложение само выходит на экран: иначе человек
    /// остаётся в браузере и не понимает, что вход прошёл.
    #[test]
    fn accepted_code_brings_app_to_front() {
        let src = include_str!("google_ocr.rs");
        let body = crate::test_util::body_of(
            src,
            "fn login_phase1(cfg: &GoogleConfig) -> Result<Option<LoginOk>, String> {",
        );
        assert!(
            body.contains("crate::android_glue::bring_to_front()"),
            "после кода приложение не возвращается на экран"
        );
    }

    /// Адрес возврата постоянный: его прописывают в консоли Google один раз.
    #[test]
    fn return_port_is_fixed_for_google_console() {
        assert_eq!(LOOPBACK_PORT, 8765, "адрес возврата должен быть постоянным");
        let src = include_str!("google_ocr.rs");
        let body = crate::test_util::body_of(src, "fn bind_loopback() -> std::io::Result<TcpListener> {");
        assert!(
            body.contains("LOOPBACK_PORT"),
            "порт возврата снова случайный: Google ответит redirect_uri_mismatch"
        );
        let bound = bind_loopback().expect("порт возврата");
        let port = bound.local_addr().expect("адрес").port();
        assert_ne!(port, 0, "порт не выбран");
        if TcpListener::bind(("127.0.0.1", LOOPBACK_PORT)).is_ok() {
            assert_eq!(port, LOOPBACK_PORT, "порт возврата уехал с постоянного");
        }
    }

    #[test]
    fn pending_code_expires_before_google_does() {
        assert!(!expired(Duration::from_secs(60)), "свежий код обмениваем");
        assert!(!expired(PENDING_TTL), "на границе ещё обмениваем");
        assert!(expired(Duration::from_secs(600)), "просроченный не обмениваем");
    }

    fn is_pending() -> bool {
        PENDING.lock().map(|s| s.is_some()).unwrap_or(false)
    }

    #[test]
    fn exchange_retries_only_when_no_answer() {
        let net = "нет связи с Google: Connection Failed";
        assert!(should_retry_exchange(net, 0), "потеря связи — повторяем");
        assert!(!should_retry_exchange(net, 1), "второй раз не повторяем");
        assert!(
            !should_retry_exchange("Google отказал: invalid_grant", 0),
            "отказ Google повтором не лечится"
        );
    }

    #[test]
    fn tidy_error_drops_urls_and_fits_three_lines() {
        let raw = "https://oauth2.googleapis.com/token: Connection Failed: tls handshake failed";
        let t = tidy_error(raw);
        assert!(!t.contains("http"), "адрес остался в тексте: {t}");
        assert!(t.contains("tls handshake failed"), "причина потерялась: {t}");
        assert!(t.chars().count() <= 80, "длиннее 80 символов: {t}");
        assert_eq!(tidy_error("https://x.y/z"), "нет ответа", "одна ссылка — нет причины");
    }

    #[test]
    fn short_login_error_speaks_to_storekeeper() {
        let net = short_login_error("нет связи с Google: Connection Failed");
        assert!(net.contains("Проверьте интернет"), "нет подсказки: {net}");
        assert!(!net.contains("http"), "адрес в подсказке: {net}");
        let slow = short_login_error("вход в Google не завершён за 3 минуты");
        assert!(slow.contains("3 минут"), "срок не назван: {slow}");
        let state = short_login_error("ответ Google не совпал по state");
        assert!(state.contains("Войдите ещё раз"), "нет выхода: {state}");
        let long = short_login_error(&"очень длинная причина ".repeat(20));
        assert!(long.chars().count() <= 120, "не влезет в три строки: {}", long.chars().count());
    }

    #[test]
    fn stray_browser_request_is_not_a_redirect() {
        assert!(!has_redirect_params(""), "пустой запрос не ответ Google");
        assert!(!has_redirect_params("/favicon.ico"), "favicon не ответ Google");
        assert!(has_redirect_params("code=4/abc&state=xyz"));
        assert!(has_redirect_params("error=access_denied&state=xyz"));
    }

    #[test]
    fn redirect_parsed_and_error_reported() {
        let (code, state) = parse_redirect("state=abc&code=4%2F0Ab&scope=x").unwrap();
        assert_eq!(code, "4/0Ab");
        assert_eq!(state, "abc");
        let err = parse_redirect("error=access_denied").unwrap_err();
        assert!(err.contains("access_denied"), "нет причины: {err}");
    }

    #[test]
    fn multipart_has_metadata_and_jpeg() {
        let body = multipart_body("B", b"\xFF\xD8jpeg");
        let text = String::from_utf8_lossy(&body).into_owned();
        assert!(text.contains("\"mimeType\":\"application/vnd.google-apps.document\""));
        assert!(text.contains("Content-Type: image/jpeg"));
        assert!(text.ends_with("--B--\r\n"));
        assert!(body.windows(2).any(|w| w == b"\xFF\xD8"));
    }

    #[test]
    fn text_lines_trimmed_and_empties_dropped() {
        assert_eq!(
            lines_from_text("Футер\r\n\r\n  Цвет: синий \n"),
            vec!["Футер", "Цвет: синий"]
        );
    }

    #[test]
    fn unauthorized_config_is_not_ready() {
        let mut cfg = GoogleConfig::default();
        assert!(!cfg.is_authorized());
        cfg.client_id = "id".into();
        cfg.client_secret = "secret".into();
        assert!(cfg.has_client());
        assert!(!cfg.is_authorized(), "без refresh_token входа нет");
        cfg.refresh_token = "r".into();
        assert!(cfg.is_authorized());
    }
}
