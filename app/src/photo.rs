//! Поиск свежих photos на устройстве для режима «добавить из фото».

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug)]
pub struct PhotoItem {
    pub path: PathBuf,
    pub title: String,
    pub subtitle: String,
}

fn photo_roots() -> Vec<PathBuf> {
    #[cfg(target_os = "android")]
    {
        let base = "/storage/emulated/0";
        [
            "DCIM/Camera",
            "DCIM",
            "Pictures",
            "Pictures/Telegram",
            "Download",
            "Documents",
            "Telegram",
            "Android/media/org.telegram.messenger/Telegram/Telegram Images",
            "WhatsApp/Media/WhatsApp Images",
            "Screenshots",
        ]
        .iter()
        .map(|p| PathBuf::from(base).join(p))
        .collect()
    }
    #[cfg(not(target_os = "android"))]
    {
        let home = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        vec![
            home.join("Pictures"),
            home.join("Downloads"),
            home.join("Desktop"),
        ]
    }
}

fn is_image(path: &Path) -> bool {
    match path.extension().and_then(|e| e.to_str()) {
        Some(e) => matches!(
            e.to_ascii_lowercase().as_str(),
            "jpg" | "jpeg" | "png" | "webp" | "bmp"
        ),
        None => false,
    }
}

fn fmt_mtime(secs: i64) -> String {
    if secs <= 0 {
        return String::new();
    }
    let days = secs / 86400;
    let rem = secs % 86400;
    let (h, m) = (rem / 3600, (rem % 3600) / 60);
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if mo <= 2 { y + 1 } else { y };
    format!("{:02}.{:02}.{} {:02}:{:02}", d, mo, y, h, m)
}

fn scan(dir: &Path, depth: u32, out: &mut Vec<(i64, PathBuf)>) {
    if depth == 0 || out.len() >= 400 {
        return;
    }
    let rd = match std::fs::read_dir(dir) {
        Ok(r) => r,
        Err(_) => return,
    };
    for entry in rd.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') {
            continue;
        }
        let ft = match entry.file_type() {
            Ok(t) => t,
            Err(_) => continue,
        };
        if ft.is_dir() {
            scan(&path, depth - 1, out);
        } else if ft.is_file() && is_image(&path) {
            let secs = entry
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            out.push((secs, path));
        }
    }
}

pub fn list_recent_photos(limit: usize) -> Vec<PhotoItem> {
    let mut found: Vec<(i64, PathBuf)> = Vec::new();
    for root in photo_roots() {
        scan(&root, 2, &mut found);
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    found.dedup_by(|a, b| a.1 == b.1);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    found
        .into_iter()
        .take(limit)
        .map(|(secs, path)| {
            let title = path
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| path.to_string_lossy().to_string());
            let size_kb = std::fs::metadata(&path)
                .map(|m| m.len() / 1024)
                .unwrap_or(0);
            let when = if secs > 0 { fmt_mtime(secs) } else { String::new() };
            let age = if secs > 0 && now > secs {
                let mins = (now - secs) / 60;
                if mins < 60 {
                    format!("{} мин назад", mins.max(1))
                } else if mins < 60 * 24 {
                    format!("{} ч назад", mins / 60)
                } else {
                    format!("{} дн назад", mins / (60 * 24))
                }
            } else {
                String::new()
            };
            let dir = path
                .parent()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default();
            PhotoItem {
                path,
                title,
                subtitle: format!("{} | {} КБ | {} | {}", when, size_kb, age, dir)
                    .trim_end_matches(" | ")
                    .to_string(),
            }
        })
        .collect()
}
