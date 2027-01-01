//! Чтение штрихкода с этикетки ролика тем же кадром, что уходит в OCR.
//!
//! Кадр приходит от камеры в RGB, а декодеру нужна яркость: перевод одного канала
//! в серый дешевле, чем второй проход по кадру в другом потоке. Код читается в
//! потоке камеры, интерфейс получает только строку цифр — доска и база живут в
//! потоке UI и из камеры не трогаются.

use std::sync::Mutex;

/// Яркость по стандартным весам ITU-R BT.601.
pub fn to_gray(rgb: &[u8], width: u32, height: u32) -> Vec<u8> {
    let px = (width as usize) * (height as usize);
    if rgb.len() < px * 3 {
        return Vec::new();
    }
    rgb.chunks_exact(3)
        .take(px)
        .map(|p| ((p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114) / 1000) as u8)
        .collect()
}

/// Прочитать код с кадра. `None` — на кадре штрихкода нет или он не читается.
pub fn read_code(rgb: &[u8], width: u32, height: u32) -> Option<String> {
    let gray = to_gray(rgb, width, height);
    if gray.is_empty() {
        return None;
    }
    neurocore::barcode::decode_frame(&gray, width, height).map(|b| b.text)
}

/// Не отправлять в интерфейс один и тот же код каждый кадр: этикетка висит в кадре
/// секундами, а обновление свойств на каждый кадр — лишняя работа в потоке UI.
#[derive(Default)]
pub struct LastCode(Mutex<Option<String>>);

impl LastCode {
    /// true — код новый (или предыдущий был сброшен) и его надо показать.
    pub fn accept(&self, code: &str) -> bool {
        match self.0.lock() {
            Ok(mut last) => {
                if last.as_deref() == Some(code) {
                    return false;
                }
                *last = Some(code.to_string());
                true
            }
            Err(_) => true,
        }
    }

    /// Забыть код: камеру перезапустили, этикетку убрали.
    pub fn clear(&self) {
        if let Ok(mut last) = self.0.lock() {
            *last = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb_frame(bits: &[bool], module_px: usize, w: usize, h: usize) -> Vec<u8> {
        let gray = neurocore::barcode::render_frame(bits, module_px, w, h, 0, 9);
        let mut rgb = Vec::with_capacity(gray.len() * 3);
        for v in gray {
            rgb.extend_from_slice(&[v, v, v]);
        }
        rgb
    }

    fn sample_code() -> String {
        let head = "460123456789";
        let check = neurocore::barcode::check_digit(head).expect("контрольная цифра");
        format!("{head}{check}")
    }

    #[test]
    fn gray_uses_weights_not_first_channel() {
        // Чистый зелёный ярче чистого синего: веса 587 против 114.
        assert_eq!(to_gray(&[0, 255, 0], 1, 1), vec![149]);
        assert_eq!(to_gray(&[0, 0, 255], 1, 1), vec![29]);
        assert!(to_gray(&[1, 2, 3], 2, 2).is_empty(), "кадр короче размера");
    }

    #[test]
    fn code_is_read_from_rgb_frame() {
        let code = sample_code();
        let (_, bits) = neurocore::barcode::encode(&code).expect("код кодируется");
        let rgb = rgb_frame(&bits, 4, 520, 300);
        assert_eq!(read_code(&rgb, 520, 300), Some(code));
    }

    #[test]
    fn frame_without_code_gives_nothing() {
        let flat = vec![220u8; 320 * 200 * 3];
        assert_eq!(read_code(&flat, 320, 200), None);
        assert_eq!(read_code(&[], 0, 0), None);
    }

    #[test]
    fn same_code_is_reported_once() {
        let last = LastCode::default();
        assert!(last.accept("4601234567893"), "первый раз — новый");
        assert!(!last.accept("4601234567893"), "повтор не нужен");
        assert!(last.accept("4600000000000"), "другой код — новый");
        last.clear();
        assert!(last.accept("4601234567893"), "после сброса — снова новый");
    }
}
