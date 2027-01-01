//! Сверка метрик Inter и SF Pro: сколько трекинга добавить Inter, чтобы строка
//! занимала ту же ширину, что у SF Pro с трекингом HIG (`docs/IOS27_STYLE.md` §13.2).
//!
//! Ширина считается по Advance Width и kerning из таблиц шрифта — без Skia и без
//! лишних зависимостей. Запуск: cargo run -p font-metrics [каталог SF Pro]
use ttf_parser::{Face, GlyphId};

const STYLES: &[(&str, f32, u32, f32)] = &[
    ("Large Title", 34.0, 700, 0.40),
    ("Title1", 28.0, 700, 0.38),
    ("Title2", 22.0, 700, -0.26),
    ("Title3", 20.0, 590, -0.45),
    ("Headline", 17.0, 590, -0.43),
    ("Body", 17.0, 400, -0.43),
    ("Callout", 16.0, 400, -0.31),
    ("Subheadline", 15.0, 400, -0.23),
    ("Footnote", 13.0, 400, -0.08),
    ("Caption1", 12.0, 400, 0.0),
    ("Caption2", 11.0, 400, 0.06),
    ("XLTitle1", 48.0, 700, 0.0),
];

const INTER_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../app/ui/fonts");

const CORPUS: &[&str] = &[
    "Главная", "Ролики", "Задания", "Ещё", "Настройки", "Приёмка", "Отгрузка",
    "Заказ", "Товар", "Ячейка", "Склад", "Сканировать", "Сохранить", "Отменить",
    "Сегодня", "Вчера", "Количество", "Штрихкод", "Search", "Settings",
    "Documents", "Warehouse", "1234567890",
];

fn inter_name(weight: u32) -> &'static str {
    match weight {
        0..=350 => "Inter-Light.ttf",
        351..=450 => "Inter-Regular.ttf",
        451..=550 => "Inter-Medium.ttf",
        _ => "Inter-SemiBold.ttf",
    }
}

/// Ширина строки в пунктах: сумма advance + kerning, масштаб от units_per_em.
fn measure(face: &Face, text: &str, size: f32) -> f32 {
    let scale = size / face.units_per_em() as f32;
    let mut advance = 0.0f32;
    let mut prev: Option<GlyphId> = None;
    for c in text.chars() {
        let Some(gid) = face.glyph_index(c) else { continue };
        if let Some(p) = prev {
            let kern = face.tables().kern.and_then(|k| {
                k.subtables
                    .into_iter()
                    .filter(|s| s.horizontal)
                    .find_map(|s| s.glyphs_kerning(p, gid))
            });
            if let Some(k) = kern {
                advance += k as f32 * scale;
            }
        }
        advance += face.glyph_hor_advance(gid).unwrap_or(0) as f32 * scale;
        prev = Some(gid);
    }
    advance
}

/// Трекинг SF Pro с учётом HIG (§13.2), линейно между соседними стилями.
fn sf_tracking(size: f32) -> f32 {
    const POINTS: &[(f32, f32)] = &[
        (11.0, 0.06), (12.0, 0.0), (13.0, -0.08), (15.0, -0.23), (16.0, -0.31),
        (17.0, -0.43), (20.0, -0.45), (22.0, -0.26), (28.0, 0.38), (34.0, 0.40),
    ];
    if size <= POINTS[0].0 {
        return POINTS[0].1;
    }
    for pair in POINTS.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if size <= b.0 {
            let k = (size - a.0) / (b.0 - a.0);
            return a.1 + (b.1 - a.1) * k;
        }
    }
    POINTS[POINTS.len() - 1].1
}

/// Кегли и веса, которые реально стоят в `app/ui/app.slint`.
fn app_table(sf_dir: &str) {
    println!("| Кегль | Вес | letter-spacing |");
    println!("|---|---|---|");
    for size in [10u32, 11, 12, 13, 14, 15, 16, 17, 18, 20] {
        for weight in [400u32, 700] {
            let sf_file = if size >= 20 {
                if weight >= 590 { "SF-Pro-Display-Semibold.ttf" } else { "SF-Pro-Display-Regular.ttf" }
            } else if weight >= 550 {
                "SF-Pro-Text-Semibold.ttf"
            } else {
                "SF-Pro-Text-Regular.ttf"
            };
            let Ok(sf_data) = std::fs::read(std::path::Path::new(sf_dir).join(sf_file)) else { return };
            let inter_data = std::fs::read(format!("{INTER_DIR}/{}", inter_name(weight))).unwrap();
            let (sf, it) = (Face::parse(&sf_data, 0).unwrap(), Face::parse(&inter_data, 0).unwrap());
            let size_f = size as f32;
            let n = CORPUS.len() as f32;
            let glyphs = CORPUS.iter().map(|s| s.chars().count() as f32).sum::<f32>() / n;
            let sf_w: f32 = CORPUS.iter().map(|l| measure(&sf, l, size_f)).sum::<f32>() / n;
            let it_w: f32 = CORPUS.iter().map(|l| measure(&it, l, size_f)).sum::<f32>() / n;
            let tracking = (sf_w + sf_tracking(size_f) * (glyphs - 1.0) - it_w) / (glyphs - 1.0);
            println!("| {size} | {weight} | {tracking:+.2} |");
        }
    }
}

/// Непрерывный скан: трекинг Inter по кеглю и весу — чтобы видеть кривую,
/// а не точку. SF на кеглях ≥20 берётся Display, ниже — Text (`docs/IOS27_STYLE.md` §13.2).
fn scan(sf_dir: &str, weight: u32) {
    println!("# скан, вес {weight}");
    for size in 10..=48 {
        let sf_file = if size >= 20 {
            if weight >= 590 { "SF-Pro-Display-Semibold.ttf" } else { "SF-Pro-Display-Regular.ttf" }
        } else if weight >= 550 {
            "SF-Pro-Text-Semibold.ttf"
        } else if weight >= 480 {
            "SF-Pro-Text-Medium.ttf"
        } else {
            "SF-Pro-Text-Regular.ttf"
        };
        let Ok(sf_data) = std::fs::read(std::path::Path::new(sf_dir).join(sf_file)) else { return };
        let inter_data = std::fs::read(format!("{INTER_DIR}/{}", inter_name(weight))).unwrap();
        let (sf, it) = (Face::parse(&sf_data, 0).unwrap(), Face::parse(&inter_data, 0).unwrap());
        let size = size as f32;
        let n = CORPUS.len() as f32;
        let glyphs = CORPUS.iter().map(|s| s.chars().count() as f32).sum::<f32>() / n;
        let sf_w: f32 = CORPUS.iter().map(|l| measure(&sf, l, size)).sum::<f32>() / n;
        let it_w: f32 = CORPUS.iter().map(|l| measure(&it, l, size)).sum::<f32>() / n;
        println!("{size:>3}: {:+0.2}", (sf_w - it_w) / (glyphs - 1.0));
    }
}

fn main() {
    let sf_dir = std::env::args()
        .skip(1)
        .find(|a| !a.starts_with("--"))
        .unwrap_or_else(|| "/workspace/apple-resources/fonts-subset".into());
    if std::env::args().any(|a| a == "--app") {
        app_table(&sf_dir);
        return;
    }
    if std::env::args().any(|a| a == "--scan") {
        for w in [400u32, 500, 590, 700] {
            scan(&sf_dir, w);
        }
        return;
    }

    println!("| Стиль | Кегль | Вес | Трекинг SF | SF, pt | Inter, pt | Трекинг Inter |");
    println!("|---|---|---|---|---|---|---|");
    let mut table = Vec::new();
    for (name, size, weight, sf_tracking) in STYLES {
        let sf_file = if *size >= 20.0 {
            if *weight >= 590 { "SF-Pro-Display-Semibold.ttf" } else { "SF-Pro-Display-Regular.ttf" }
        } else if *weight >= 550 {
            "SF-Pro-Text-Semibold.ttf"
        } else if *weight >= 480 {
            "SF-Pro-Text-Medium.ttf"
        } else {
            "SF-Pro-Text-Regular.ttf"
        };
        let sf_data = match std::fs::read(std::path::Path::new(&sf_dir).join(sf_file)) {
            Ok(d) => d,
            Err(_) => {
                println!("| {name} | {size} | {weight} | — | — | — | шрифт SF Pro не найден |");
                continue;
            }
        };
        let inter_data = std::fs::read(format!("{INTER_DIR}/{}", inter_name(*weight))).unwrap();
        let (sf, it) = (Face::parse(&sf_data, 0).unwrap(), Face::parse(&inter_data, 0).unwrap());

        let (mut sf_sum, mut it_sum) = (0.0f32, 0.0f32);
        for line in CORPUS {
            let glyphs = line.chars().count() as f32;
            sf_sum += measure(&sf, line, *size) + sf_tracking * (glyphs - 1.0);
            it_sum += measure(&it, line, *size);
        }
        let n = CORPUS.len() as f32;
        let glyphs = CORPUS.iter().map(|s| s.chars().count() as f32).sum::<f32>() / n;
        let (sf_w, it_w) = (sf_sum / n, it_sum / n);
        let tracking = (sf_w - it_w) / (glyphs - 1.0);
        println!(
            "| {name} | {size} | {weight} | {sf_tracking:+.2} | {sf_w:.2} | {it_w:.2} | **{tracking:+.2}** |"
        );
        table.push((*name, *size, *weight, tracking));
    }

    println!("\nSlint-строки (px = pt):");
    for (name, size, weight, tracking) in &table {
        println!("  // {name}: {size} pt, вес {weight}");
        println!("  font-size: {size}px; font-weight: {weight}; letter-spacing: {tracking:+.2}px;");
    }
}
