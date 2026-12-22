//! Разбор текста этикетки ролика ткани (результат OCR).
//!
//! На этикетке печатается таблица: слева подписи `Design Name`, `Colour Name`,
//! `Width`, `Gross Meters`, `Net Meters`, `Lot No.`, справа — значения.
//! Для ролика нужны только название ткани, цвет и метраж; если метража два
//! (Gross и Net), берётся наименьший.

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LabelLine {
    pub text: String,
    /// Координата вдоль строки этикетки (слева направо).
    pub x: f64,
    /// Координата поперёк строк (сверху вниз), после выравнивания поворота.
    pub y: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LabelParse {
    pub name: String,
    pub color: String,
    pub meters: Option<f64>,
    pub raw: Vec<String>,
}

impl LabelParse {
    pub fn is_complete(&self) -> bool {
        !self.name.is_empty() && !self.color.is_empty() && self.meters.is_some()
    }

    pub fn meters_text(&self) -> String {
        self.meters.map(format_meters).unwrap_or_default()
    }
}

pub fn format_meters(v: f64) -> String {
    let r = (v * 10.0).round() / 10.0;
    if (r - r.round()).abs() < 1e-9 {
        format!("{}", r.round() as i64)
    } else {
        format!("{}", r)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowKind {
    Design,
    Colour,
    Width,
    Meters,
    Lot,
}

fn normalize(s: &str) -> String {
    s.trim()
        .trim_matches(|c: char| c == ':' || c == ';' || c == '|' || c == ',')
        .trim()
        .to_string()
}

fn classify(text: &str) -> Option<RowKind> {
    let l = text.to_lowercase();
    if l.contains("colour") || l.contains("color") || l.contains("цвет") || l.contains("колер") {
        Some(RowKind::Colour)
    } else if l.contains("design")
        || l.contains("наимен")
        || l.contains("назван")
        || l.contains("артикул")
        || (l.contains("name") && !l.contains("colour"))
    {
        Some(RowKind::Design)
    } else if l.contains("width") || l.contains("ширин") {
        Some(RowKind::Width)
    } else if l.contains("meter")
        || l.contains("metr")
        || l.contains("метр")
        || l.contains("gross")
        || l.contains("net")
    {
        Some(RowKind::Meters)
    } else if l.contains("lot") || l.contains("парт") || l.contains("batch") {
        Some(RowKind::Lot)
    } else {
        None
    }
}

fn is_label_word(w: &str) -> bool {
    let l = w
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase();
    matches!(
        l.as_str(),
        "design"
            | "name"
            | "colour"
            | "color"
            | "width"
            | "gross"
            | "net"
            | "meters"
            | "meter"
            | "metr"
            | "lot"
            | "no"
            | "n"
            | "наименование"
            | "название"
            | "цвет"
            | "ширина"
            | "метраж"
            | "метров"
            | "партия"
            | "номер"
            | "артикул"
            | "м"
            | "м."
    ) || l.chars().all(|c| c == '№' || c == '.')
}

/// Убрать с начала строки слова-подписи, оставив значение.
fn strip_label_prefix(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut i = 0;
    while i < words.len() && is_label_word(words[i]) {
        i += 1;
    }
    words[i..].join(" ")
}

fn has_digit(s: &str) -> bool {
    s.chars().any(|c| c.is_ascii_digit())
}

/// Первое положительное число в строке (поддерживает запятую как разделитель).
pub fn parse_first_number(s: &str) -> Option<f64> {
    let bytes: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            let mut buf: String = bytes[start..i].iter().collect();
            if i + 1 < bytes.len() && (bytes[i] == '.' || bytes[i] == ',') && bytes[i + 1].is_ascii_digit() {
                buf.push('.');
                i += 1;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    buf.push(bytes[i]);
                    i += 1;
                }
            }
            if let Ok(v) = buf.parse::<f64>() {
                if v.is_finite() && v > 0.0 {
                    return Some(v);
                }
            }
        } else {
            i += 1;
        }
    }
    None
}

/// Числа, за которыми стоит единица «м»/«M» (но не «см»/«CM»).
pub fn meter_values_in_text(s: &str) -> Vec<f64> {
    let chars: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_digit() {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            let mut buf: String = chars[start..i].iter().collect();
            if i + 1 < chars.len() && (chars[i] == '.' || chars[i] == ',') && chars[i + 1].is_ascii_digit() {
                buf.push('.');
                i += 1;
                while i < chars.len() && chars[i].is_ascii_digit() {
                    buf.push(chars[i]);
                    i += 1;
                }
            }
            let mut j = i;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            if j < chars.len() {
                let unit = chars[j].to_lowercase().next().unwrap_or(' ');
                let next_is_alpha = j + 1 < chars.len() && chars[j + 1].is_alphabetic();
                if (unit == 'm' || unit == 'м') && !next_is_alpha {
                    if let Ok(v) = buf.parse::<f64>() {
                        if v.is_finite() && v > 0.0 {
                            out.push(v);
                        }
                    }
                }
            }
        } else {
            i += 1;
        }
    }
    out
}

fn clean_name(s: &str) -> String {
    let t = s
        .trim()
        .trim_matches(|c: char| c == ':' || c == ';' || c == '"' || c == '\'' || c == '|' || c == '.')
        .trim();
    if t.is_empty() {
        return String::new();
    }
    let upper = t.chars().filter(|c| c.is_uppercase()).count();
    let lower = t.chars().filter(|c| c.is_lowercase()).count();
    // OCR любит ломать регистр («ФОРтИС»): если заглавных не меньше, выравниваем.
    if upper > 0 && lower > 0 && upper >= lower {
        t.to_uppercase()
    } else {
        t.to_string()
    }
}

fn clean_color(s: &str) -> String {
    let t = s.trim();
    if t.is_empty() {
        return String::new();
    }
    if let Some(v) = parse_first_number(t) {
        let r = v.round();
        if (v - r).abs() < 1e-9 {
            return format!("{}", r as i64);
        }
        return format_meters(v);
    }
    t.trim_matches(|c: char| c == ':' || c == ';' || c == '|')
        .trim()
        .to_string()
}

fn clean_value(text: &str, kind: RowKind) -> String {
    match kind {
        RowKind::Design => clean_name(text),
        RowKind::Colour => clean_color(text),
        RowKind::Width | RowKind::Lot => String::new(),
        RowKind::Meters => String::new(),
    }
}

/// Разобрать строки OCR, уже выровненные по строкам этикетки (x — вдоль строки, y — вниз).
pub fn parse_label(lines: &[LabelLine]) -> LabelParse {
    let mut items: Vec<LabelLine> = lines
        .iter()
        .filter_map(|l| {
            let t = normalize(&l.text);
            if t.is_empty() {
                None
            } else {
                Some(LabelLine { text: t, x: l.x, y: l.y })
            }
        })
        .collect();
    let raw: Vec<String> = items.iter().map(|l| l.text.clone()).collect();
    if items.is_empty() {
        return LabelParse::default();
    }
    items.sort_by(|a, b| a.y.partial_cmp(&b.y).unwrap_or(std::cmp::Ordering::Equal));

    let ymin = items.first().map(|l| l.y).unwrap_or(0.0);
    let ymax = items.last().map(|l| l.y).unwrap_or(0.0);
    let span = (ymax - ymin).max(1.0);
    let tol = if items.len() <= 1 { f64::INFINITY } else { (span * 0.045).max(10.0) };

    let mut rows: Vec<Vec<&LabelLine>> = Vec::new();
    let mut row_y: Vec<f64> = Vec::new();
    for l in &items {
        let last_y = row_y.last().copied();
        let same = match last_y {
            Some(cy) => (l.y - cy).abs() <= tol,
            None => false,
        };
        if same {
            let idx = rows.len() - 1;
            rows[idx].push(l);
            let n = rows[idx].len() as f64;
            row_y[idx] = (row_y[idx] * (n - 1.0) + l.y) / n;
        } else {
            rows.push(vec![l]);
            row_y.push(l.y);
        }
    }

    let mut name = String::new();
    let mut color = String::new();
    let mut meter_candidates: Vec<f64> = Vec::new();
    let mut row_values: Vec<String> = Vec::new();

    for row in &mut rows {
        row.sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal));
        let label_pos = row.iter().position(|l| classify(&l.text).is_some());
        let kind = label_pos.and_then(|p| classify(&row[p].text));

        let mut value_text = String::new();
        if let Some(p) = label_pos {
            // Значение — правая колонка (текст правее подписи, не являющийся подписью).
            let right: Vec<&&LabelLine> = row[p + 1..]
                .iter()
                .filter(|l| classify(&l.text).is_none() || !has_alpha_only_label(l))
                .collect();
            if let Some(v) = right.last() {
                value_text = v.text.clone();
            } else {
                // Подпись и значение склеены в одну строку OCR.
                let merged = strip_label_prefix(&row[p].text);
                if !merged.is_empty() && merged != row[p].text {
                    value_text = merged;
                } else if row.len() > 1 {
                    let other = row
                        .iter()
                        .enumerate()
                        .rev()
                        .find(|(i, _)| *i != p)
                        .map(|(_, l)| *l);
                    if let Some(o) = other {
                        if classify(&o.text).is_none() {
                            value_text = o.text.clone();
                        }
                    }
                }
            }
            if let Some(k) = kind {
                match k {
                    RowKind::Design => {
                        if name.is_empty() {
                            name = clean_value(&value_text, k);
                        }
                    }
                    RowKind::Colour => {
                        if color.is_empty() {
                            color = clean_value(&value_text, k);
                        }
                    }
                    RowKind::Meters => {
                        if let Some(v) = parse_first_number(&value_text) {
                            meter_candidates.push(v);
                        }
                    }
                    RowKind::Width | RowKind::Lot => {}
                }
            }
        } else {
            // Строка без распознанной подписи: значение — правый элемент.
            if let Some(v) = row.last() {
                value_text = v.text.clone();
            }
        }
        let v = value_text.trim().to_string();
        if !v.is_empty() {
            row_values.push(v);
        }
    }

    // Резерв: подписи не распознаны — опираемся на порядок строк этикетки.
    if name.is_empty() {
        if let Some(first) = row_values.first() {
            if classify(first).is_none() {
                name = clean_name(first);
            }
        }
    }
    if color.is_empty() && row_values.len() >= 2 {
        color = clean_color(&row_values[1]);
    }
    if meter_candidates.is_empty() {
        for l in &items {
            if classify(&l.text) == Some(RowKind::Meters) {
                continue;
            }
            meter_candidates.extend(meter_values_in_text(&l.text));
        }
    }

    let meters = meter_candidates
        .into_iter()
        .filter(|v| v.is_finite() && *v > 0.0)
        .min_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));

    LabelParse { name, color, meters, raw }
}

fn has_alpha_only_label(l: &LabelLine) -> bool {
    let has_digit = l.text.chars().any(|c| c.is_ascii_digit());
    !has_digit && classify(&l.text).is_some()
}

/// Разбор простого списка строк без координат (первая подпись — значение).
pub fn parse_label_strings(lines: &[String]) -> LabelParse {
    let mut geo: Vec<LabelLine> = Vec::new();
    let mut i = 0usize;
    let mut y = 0.0;
    while i < lines.len() {
        let text = normalize(&lines[i]);
        i += 1;
        if text.is_empty() {
            continue;
        }
        if let Some(kind) = classify(&text) {
            let rest = strip_label_prefix(&text);
            if !rest.is_empty() && rest != text {
                geo.push(LabelLine { text: rest.clone(), x: 300.0, y });
                // Подпись и значение в одной строке: заменяем на ключ слева + значение справа.
                geo.push(LabelLine { text: text.clone(), x: 0.0, y });
            } else {
                geo.push(LabelLine { text: text.clone(), x: 0.0, y });
                if i < lines.len() {
                    let v = normalize(&lines[i]);
                    if !v.is_empty() && classify(&v).is_none() {
                        geo.push(LabelLine { text: v, x: 300.0, y });
                        i += 1;
                    }
                }
            }
            let _ = kind;
        } else {
            geo.push(LabelLine { text, x: 300.0, y });
        }
        y += 100.0;
    }
    parse_label(&geo)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(pairs: &[(&str, f64, f64)]) -> Vec<LabelLine> {
        pairs
            .iter()
            .map(|(t, x, y)| LabelLine { text: t.to_string(), x: *x, y: *y })
            .collect()
    }

    fn parse_ocr(rows: &[(&str, &str)]) -> LabelParse {
        let mut v = Vec::new();
        for (i, (left, right)) in rows.iter().enumerate() {
            let y = i as f64 * 100.0;
            v.push(LabelLine { text: left.to_string(), x: 100.0, y });
            v.push(LabelLine { text: right.to_string(), x: 500.0, y: y + 2.0 });
        }
        parse_label(&v)
    }

    #[test]
    fn label_2608_measures() {
        let p = parse_ocr(&[
            ("Design Name", "2608"),
            ("Colour Name", "14"),
            ("Width", "143 CM"),
            ("Gross Meters", "43.5 M"),
            ("Net Meters", "43.5 M"),
            ("Lot No.", "3019#"),
        ]);
        assert_eq!(p.name, "2608");
        assert_eq!(p.color, "14");
        assert_eq!(p.meters, Some(43.5));
        assert!(p.is_complete());
    }

    #[test]
    fn label_fortis() {
        let p = parse_ocr(&[
            ("Design Name", "ФОРтИС"),
            ("Colour Name", "6"),
            ("Width", "142±2 CM"),
            ("Gross Meters", "30.5 M"),
            ("Net Meters", "30.5 M"),
            ("Lot No.", "11"),
        ]);
        assert_eq!(p.name, "ФОРТИС");
        assert_eq!(p.color, "6");
        assert_eq!(p.meters, Some(30.5));
    }

    #[test]
    fn two_meters_take_smallest() {
        let p = parse_ocr(&[
            ("Design Name", "2608"),
            ("Colour Name", "14"),
            ("Width", "143 CM"),
            ("Gross Meters", "46.0 M"),
            ("Net Meters", "43.5 M"),
        ]);
        assert_eq!(p.meters, Some(43.5));
        assert_eq!(p.meters_text(), "43.5");
    }

    #[test]
    fn comma_decimal_and_cyrillic_unit() {
        let p = parse_ocr(&[
            ("Design Name", "2608"),
            ("Colour Name", "14"),
            ("Gross Meters", "44,0 м"),
            ("Net Meters", "43,5 м"),
        ]);
        assert_eq!(p.meters, Some(43.5));
    }

    #[test]
    fn merged_keyword_and_value() {
        let p = parse_label_strings(&[
            "Design Name 2608".to_string(),
            "Colour Name 14".to_string(),
            "Width 143 CM".to_string(),
            "Gross Meters 43.5 M".to_string(),
            "Net Meters 43.5 M".to_string(),
        ]);
        assert_eq!(p.name, "2608");
        assert_eq!(p.color, "14");
        assert_eq!(p.meters, Some(43.5));
    }

    #[test]
    fn no_keywords_fallback_by_rows() {
        let p = parse_label_strings(&[
            "ФОРТИС".to_string(),
            "6".to_string(),
            "142 CM".to_string(),
            "30.5 M".to_string(),
            "30.5 M".to_string(),
        ]);
        assert_eq!(p.name, "ФОРТИС");
        assert_eq!(p.color, "6");
        assert_eq!(p.meters, Some(30.5));
    }

    #[test]
    fn meter_unit_not_cm() {
        assert!(meter_values_in_text("142 CM").is_empty());
        assert_eq!(meter_values_in_text("43.5 M"), vec![43.5]);
        assert_eq!(meter_values_in_text("30,5м"), vec![30.5]);
    }

    #[test]
    fn rotated_reading_order_after_alignment() {
        // Точки уже выровнены по повороту текста (u/v), строки идут подряд.
        let p = parse_label(&lines(&[
            ("Design Name", 100.0, 10.0),
            ("ФОРтИС", 500.0, 12.0),
            ("Colour Name", 100.0, 110.0),
            ("6", 500.0, 112.0),
            ("Gross Meters", 100.0, 310.0),
            ("31.0 M", 500.0, 312.0),
            ("Net Meters", 100.0, 410.0),
            ("30.5 M", 500.0, 411.0),
        ]));
        assert_eq!(p.name, "ФОРТИС");
        assert_eq!(p.color, "6");
        assert_eq!(p.meters, Some(30.5));
    }
}
