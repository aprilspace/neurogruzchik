//! Чтение линейных штрихкодов (EAN-13 и EAN-8) с кадра камеры чистым Rust.
//!
//! Зачем: на складе ролик ищут по партии/коду, а не глазами по списку. Код с этикетки
//! читается кадром камеры, найденный ролик показывается сразу.
//!
//! Решение: без внешних крейтов и без Java — QR-декодер (Рид–Соломон, маски, поиск
//! углов) сюда не входит, его отдельная задача. EAN-13/EAN-8 — это 95 и 67 модулей
//! в строке, поэтому кадр читается построчно: находим крайние тёмные пиксели, считаем
//! ширину модуля и сверяем шаблоны цифр. Проверка контрольной суммы отсекает мусор.

use crate::board::Board;
use crate::model::Roll;

/// Что удалось прочитать.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Barcode {
    pub kind: BarcodeKind,
    /// Только цифры, без пробелов и разделителей.
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarcodeKind {
    Ean13,
    Ean8,
}

impl BarcodeKind {
    pub fn modules(self) -> usize {
        match self {
            BarcodeKind::Ean13 => 95,
            BarcodeKind::Ean8 => 67,
        }
    }

    pub fn digits(self) -> usize {
        match self {
            BarcodeKind::Ean13 => 13,
            BarcodeKind::Ean8 => 8,
        }
    }
}

/// L-шаблоны левой половины (нечётный паритет).
const L: [&str; 10] = [
    "0001101", "0011001", "0010011", "0111101", "0100011", "0110001", "0101111", "0111011",
    "0110111", "0001011",
];

/// R-шаблоны правой половины.
const R: [&str; 10] = [
    "1110010", "1100110", "1101100", "1000010", "1011100", "1001110", "1010000", "1000100",
    "1001000", "1110100",
];

/// G-шаблоны (зеркальные R) левой половины, чётный паритет.
const G: [&str; 10] = [
    "0100111", "0110011", "0011011", "0100001", "0011101", "0111001", "0000101", "0010001",
    "0001001", "0010111",
];

/// Первая цифра EAN-13 по паритету левых шести цифр (1 — G, 0 — L).
const PARITY: [&str; 10] = [
    "000000", "001011", "001101", "001110", "010011", "011001", "011100", "010101", "010110",
    "011010",
];

/// Сколько пикселей минимум на модуль: ниже этого кадр слишком мелкий для чтения.
const MIN_MODULE_PX: f32 = 1.2;

/// Прочитать штрихкод с серого кадра. Строки идут с шагом, чтобы не читать кадр целиком:
/// штрихкод занимает заметную часть высоты, а кадр — до 720 строк.
pub fn decode_frame(gray: &[u8], width: u32, height: u32) -> Option<Barcode> {
    let (w, h) = (width as usize, height as usize);
    if w < 64 || h < 8 || gray.len() < w * h {
        return None;
    }
    let step = (h / 24).max(1);
    let mut y = step / 2;
    while y < h {
        let row = &gray[y * w..(y + 1) * w];
        if let Some(b) = decode_row(row) {
            return Some(b);
        }
        y += step;
    }
    None
}

/// Прочитать штрихкод с одной строки кадра. Строка читается и в обратную сторону:
/// этикетку прикладывают как получится.
pub fn decode_row(row: &[u8]) -> Option<Barcode> {
    if let Some(b) = decode_row_forward(row) {
        return Some(b);
    }
    let rev: Vec<u8> = row.iter().rev().copied().collect();
    decode_row_forward(&rev)
}

fn decode_row_forward(row: &[u8]) -> Option<Barcode> {
    let (first, last, threshold) = dark_span(row)?;
    let span = (last + 1 - first) as f32;
    for kind in [BarcodeKind::Ean13, BarcodeKind::Ean8] {
        let module = span / kind.modules() as f32;
        if module < MIN_MODULE_PX {
            continue;
        }
        let bits = sample_bits(row, first, module, kind.modules(), threshold);
        if let Some(text) = decode_bits(&bits, kind) {
            return Some(Barcode { kind, text });
        }
    }
    None
}

/// Крайние тёмные пиксели строки и порог «тёмное» посередине между крайними яркостями.
fn dark_span(row: &[u8]) -> Option<(usize, usize, u8)> {
    let min = *row.iter().min()?;
    let max = *row.iter().max()?;
    if max.saturating_sub(min) < 40 {
        return None;
    }
    let threshold = min + (max - min) / 2;
    let first = row.iter().position(|&v| v < threshold)?;
    let last = row.iter().rposition(|&v| v < threshold)?;
    if last <= first {
        return None;
    }
    Some((first, last, threshold))
}

/// Отсчёт модулей от первого тёмного пикселя: в каждом модуле берутся три точки,
/// решение по большинству — так одиночный шумный пиксель не переворачивает модуль.
fn sample_bits(row: &[u8], first: usize, module: f32, count: usize, threshold: u8) -> Vec<bool> {
    let mut bits = Vec::with_capacity(count);
    for i in 0..count {
        let start = first as f32 + i as f32 * module;
        let mut dark = 0;
        for k in 1..=3 {
            let x = (start + module * k as f32 / 4.0).round() as usize;
            if row.get(x).is_some_and(|&v| v < threshold) {
                dark += 1;
            }
        }
        bits.push(dark >= 2);
    }
    bits
}

fn decode_bits(bits: &[bool], kind: BarcodeKind) -> Option<String> {
    let digits = match kind {
        BarcodeKind::Ean13 => {
            if !guard(bits, 0) || !guard(bits, 92) || !center_guard(bits, 45) {
                return None;
            }
            let mut parity = String::with_capacity(6);
            let mut out = String::with_capacity(13);
            for d in 0..6 {
                let (digit, odd) = match_digit(&bits[3 + d * 7..3 + (d + 1) * 7], true)?;
                parity.push(if odd { '0' } else { '1' });
                out.push(char::from(b'0' + digit as u8));
            }
            let first = PARITY.iter().position(|p| *p == parity)?;
            out.insert(0, char::from(b'0' + first as u8));
            for d in 0..6 {
                let (digit, _) = match_digit(&bits[50 + d * 7..50 + (d + 1) * 7], false)?;
                out.push(char::from(b'0' + digit as u8));
            }
            out
        }
        BarcodeKind::Ean8 => {
            if !guard(bits, 0) || !guard(bits, 64) || !center_guard(bits, 31) {
                return None;
            }
            let mut out = String::with_capacity(8);
            for d in 0..4 {
                let (digit, _) = match_digit(&bits[3 + d * 7..3 + (d + 1) * 7], true)?;
                out.push(char::from(b'0' + digit as u8));
            }
            for d in 0..4 {
                let (digit, _) = match_digit(&bits[36 + d * 7..36 + (d + 1) * 7], false)?;
                out.push(char::from(b'0' + digit as u8));
            }
            out
        }
    };
    if checksum_ok(&digits) {
        Some(digits)
    } else {
        None
    }
}

/// Стартовый и концевой знак: 101.
fn guard(bits: &[bool], at: usize) -> bool {
    bits.get(at) == Some(&true) && bits.get(at + 1) == Some(&false) && bits.get(at + 2) == Some(&true)
}

/// Центральный знак: 01010.
fn center_guard(bits: &[bool], at: usize) -> bool {
    bits.get(at..at + 5) == Some(&[false, true, false, true, false][..])
}

/// Ближайшая цифра по шаблону: у левой половины два набора (L и G), паритет и есть
/// вторая половина ответа. Допускается одно расхождение — кадр с камеры шумный.
fn match_digit(bits: &[bool], left: bool) -> Option<(usize, bool)> {
    let mut best: Option<(usize, bool, usize)> = None;
    let tables: &[(&[&str; 10], bool)] = if left {
        &[(&L, true), (&G, false)]
    } else {
        &[(&R, true)]
    };
    for (table, odd) in tables {
        for (digit, pattern) in table.iter().enumerate() {
            let dist = pattern
                .bytes()
                .zip(bits.iter())
                .filter(|(p, b)| (*p == b'1') != **b)
                .count();
            if dist <= 1 && best.is_none_or(|(_, _, d)| dist < d) {
                best = Some((digit, *odd, dist));
            }
        }
    }
    best.map(|(digit, odd, _)| (digit, odd))
}

/// Контрольная сумма EAN: веса 1/3 с конца для 13 цифр и 3/1 с начала для 8.
pub fn checksum_ok(digits: &str) -> bool {
    let nums: Vec<u32> = match digits.bytes().map(|b| (b as char).to_digit(10)).collect() {
        Some(v) => v,
        None => return false,
    };
    let n = nums.len();
    if n != 13 && n != 8 {
        return false;
    }
    let sum: u32 = nums[..n - 1]
        .iter()
        .rev()
        .enumerate()
        .map(|(i, d)| d * if i % 2 == 0 { 3 } else { 1 })
        .sum();
    (10 - sum % 10) % 10 == nums[n - 1]
}

/// Контрольная цифра для первых `n-1` цифр — нужна и тестам, и вводу вручную.
pub fn check_digit(digits: &str) -> Option<u8> {
    let nums: Vec<u32> = digits
        .bytes()
        .map(|b| (b as char).to_digit(10))
        .collect::<Option<Vec<u32>>>()?;
    if nums.is_empty() {
        return None;
    }
    let sum: u32 = nums
        .iter()
        .rev()
        .enumerate()
        .map(|(i, d)| d * if i % 2 == 0 { 3 } else { 1 })
        .sum();
    Some(((10 - sum % 10) % 10) as u8)
}

/// Модули штрихкода (true — тёмный) — синтетические кадры для тестов и для подсказки
/// «как выглядит код». `digits` — полный код с контрольной цифрой.
pub fn encode(digits: &str) -> Option<(BarcodeKind, Vec<bool>)> {
    let nums: Vec<usize> = digits
        .bytes()
        .map(|b| (b as char).to_digit(10).map(|d| d as usize))
        .collect::<Option<Vec<usize>>>()?;
    if !checksum_ok(digits) {
        return None;
    }
    let mut bits: Vec<bool> = Vec::new();
    let push = |bits: &mut Vec<bool>, pat: &str| {
        bits.extend(pat.bytes().map(|b| b == b'1'));
    };
    match nums.len() {
        13 => {
            push(&mut bits, "101");
            let parity = PARITY[nums[0]];
            for (i, d) in nums[1..7].iter().enumerate() {
                let table = if parity.as_bytes()[i] == b'1' { G } else { L };
                push(&mut bits, table[*d]);
            }
            push(&mut bits, "01010");
            for d in &nums[7..] {
                push(&mut bits, R[*d]);
            }
            push(&mut bits, "101");
            Some((BarcodeKind::Ean13, bits))
        }
        8 => {
            push(&mut bits, "101");
            for d in &nums[0..4] {
                push(&mut bits, L[*d]);
            }
            push(&mut bits, "01010");
            for d in &nums[4..] {
                push(&mut bits, R[*d]);
            }
            push(&mut bits, "101");
            Some((BarcodeKind::Ean8, bits))
        }
        _ => None,
    }
}

/// Серый кадр с нарисованным штрихкодом: `module_px` пикселей на модуль, поля по краям,
/// вертикальные полосы на всю высоту. `noise` — амплитуда шума (0 — чистый кадр).
pub fn render_frame(
    bits: &[bool],
    module_px: usize,
    width: usize,
    height: usize,
    noise: u8,
    seed: u64,
) -> Vec<u8> {
    let code_w = bits.len() * module_px;
    let left = width.saturating_sub(code_w) / 2;
    let mut rng = seed | 1;
    let mut next = || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        (rng >> 24) as u8
    };
    let mut gray = vec![235u8; width * height];
    for y in 0..height {
        for (i, dark) in bits.iter().enumerate() {
            if !dark {
                continue;
            }
            for k in 0..module_px {
                let x = left + i * module_px + k;
                if x < width {
                    gray[y * width + x] = 20;
                }
            }
        }
    }
    if noise > 0 {
        for v in gray.iter_mut() {
            let n = next();
            *v = v.saturating_add(n % noise).saturating_sub(n % noise / 2);
        }
    }
    gray
}

/// Ролики, у которых код с этикетки совпадает с партией или идентификатором.
/// Пробелы и дефисы в партии не мешают: их на этикетке не печатают.
pub fn lookup<'a>(board: &'a Board, code: &str) -> Vec<&'a Roll> {
    let want: String = code.chars().filter(|c| c.is_ascii_digit()).collect();
    if want.is_empty() {
        return Vec::new();
    }
    let norm = |s: &str| -> String { s.chars().filter(|c| c.is_ascii_digit()).collect() };
    board
        .rolls
        .iter()
        .filter(|r| norm(&r.batch) == want || norm(&r.id) == want)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::demo_rolls;

    fn ean13(seed_digits: &str) -> String {
        let head = &seed_digits[..12];
        let check = check_digit(head).expect("контрольная цифра");
        format!("{head}{check}")
    }

    fn board() -> Board {
        Board {
            rolls: demo_rolls(1_700_000_000),
            tasks: Vec::new(),
            history: Vec::new(),
            territory: crate::territory::seed_territory(),
            next_roll: 100,
            next_task: 1,
            next_history: 1,
        }
    }

    #[test]
    fn check_digit_matches_known_barcode() {
        // 460123456789? — считаем сами, сверяем с ручным правилом весов 1/3 с конца.
        assert_eq!(check_digit("460123456789"), Some(3));
        assert_eq!(check_digit("4601234"), Some(0));
        assert_eq!(check_digit(""), None);
        assert_eq!(check_digit("12a4"), None);
    }

    #[test]
    fn clean_frame_reads_ean13_both_sides() {
        let code = ean13("460123456789");
        let (kind, bits) = encode(&code).expect("код кодируется");
        assert_eq!(kind, BarcodeKind::Ean13);
        assert_eq!(bits.len(), 95);
        let gray = render_frame(&bits, 3, 420, 240, 0, 7);
        let read = decode_frame(&gray, 420, 240).expect("чистый кадр читается");
        assert_eq!(read.text, code);
        // Та же этикетка вверх ногами: строка перевёрнута.
        let mut flipped = gray.clone();
        for y in 0..240 {
            flipped[y * 420..(y + 1) * 420].reverse();
        }
        let read = decode_frame(&flipped, 420, 240).expect("перевёрнутый кадр читается");
        assert_eq!(read.text, code);
    }

    #[test]
    fn noisy_frame_reads_ean13() {
        let code = ean13("460123456789");
        let (_, bits) = encode(&code).expect("код кодируется");
        let gray = render_frame(&bits, 4, 520, 300, 90, 11);
        let read = decode_frame(&gray, 520, 300).expect("кадр с шумом читается");
        assert_eq!(read.text, code);
    }

    /// Допуск на шум: у цифры разрешено одно расхождение с шаблоном, два — уже нет.
    #[test]
    fn digit_match_tolerates_one_wrong_module() {
        let mut chunk: Vec<bool> = L[5].bytes().map(|c| c == b'1').collect();
        chunk[6] = !chunk[6];
        assert_eq!(match_digit(&chunk, true), Some((5, true)), "один сбитый модуль — та же цифра");
        chunk[0] = !chunk[0];
        assert_ne!(
            match_digit(&chunk, true),
            Some((5, true)),
            "два расхождения — цифру угадывать нельзя"
        );
    }

    #[test]
    fn small_module_is_rejected_instead_of_guessed() {
        let code = ean13("460123456789");
        let (_, bits) = encode(&code).expect("код кодируется");
        // 1 пиксель на модуль: 95 пикселей на 520 — ниже порога, читать нельзя.
        let gray = render_frame(&bits, 1, 520, 120, 0, 3);
        assert_eq!(decode_frame(&gray, 520, 120), None);
    }

    #[test]
    fn ean8_reads() {
        let head = "4601234";
        let code = format!("{head}{}", check_digit(head).expect("цифра"));
        let (kind, bits) = encode(&code).expect("EAN-8 кодируется");
        assert_eq!(kind, BarcodeKind::Ean8);
        assert_eq!(bits.len(), 67);
        let gray = render_frame(&bits, 4, 400, 200, 0, 5);
        let read = decode_frame(&gray, 400, 200).expect("EAN-8 читается");
        assert_eq!(read.text, code);
    }

    #[test]
    fn broken_checksum_is_rejected() {
        let code = ean13("460123456789");
        let (_, bits) = encode(&code).expect("код кодируется");
        // Последняя цифра (контрольная) переписана шаблоном другой цифры: рамка и
        // разметка целы, а сумма не сходится — такой код принимать нельзя.
        let mut broken = bits.clone();
        for (i, ch) in R[1].bytes().enumerate() {
            broken[50 + 5 * 7 + i] = ch == b'1';
        }
        assert_ne!(broken, bits, "мутация должна менять код");
        let gray = render_frame(&broken, 3, 420, 240, 0, 7);
        assert_eq!(decode_frame(&gray, 420, 240), None, "код с плохой суммой принят");
    }

    #[test]
    fn empty_or_flat_frame_gives_nothing() {
        assert_eq!(decode_frame(&vec![235u8; 200 * 100], 200, 100), None);
        assert_eq!(decode_frame(&[], 0, 0), None);
        assert_eq!(decode_row(&[235u8; 100]), None);
    }

    #[test]
    fn lookup_finds_roll_by_batch_and_by_id() {
        let mut b = board();
        b.rolls[0].batch = "460 1234 56789".to_string();
        let found = lookup(&b, "460123456789");
        assert_eq!(found.len(), 1, "партия с пробелами должна находиться");
        assert_eq!(found[0].id, b.rolls[0].id);
        let by_id = lookup(&b, &b.rolls[1].id.clone());
        assert_eq!(by_id.len(), 1, "идентификатор тоже код");
        assert!(lookup(&b, "").is_empty());
        assert!(lookup(&b, "0000000000000").is_empty());
    }
}
