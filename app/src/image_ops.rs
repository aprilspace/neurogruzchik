//! Пиксельные операции над кадрами: повороты на 90/180/270 и уменьшение для превью.
//! Живут отдельно от камеры (Android-only), чтобы математику поворотов можно было
//! проверять тестами на обычной машине.

/// Поворот RGB-буфера по часовой стрелке на 0/90/180/270 градусов.
/// Продуктовый код зовёт `rotate_rgb_into` (без аллокации), эта обёртка — для тестов.
#[cfg(test)]
pub fn rotate_rgb(rgb: &[u8], w: u32, h: u32, deg: u32) -> (Vec<u8>, u32, u32) {
    let mut out = Vec::new();
    let (nw, nh) = rotate_rgb_into(rgb, w, h, deg, &mut out);
    (out, nw, nh)
}

/// Тот же поворот, но в переданный буфер: при достаточной ёмкости `out` аллокации нет.
/// Камера поворачивает так каждый кадр превью (9 раз в секунду), и новая аллокация на
/// 2,76 МБ за кадр — это ~25 МБ/с мусора (этап A, A12).
pub fn rotate_rgb_into(rgb: &[u8], w: u32, h: u32, deg: u32, out: &mut Vec<u8>) -> (u32, u32) {
    let deg = deg % 360;
    let (wu, hu) = (w as usize, h as usize);
    match deg {
        90 | 270 => {
            let (nw, nh) = (h, w);
            out.clear();
            out.resize(nw as usize * nh as usize * 3, 0);
            for ny in 0..nh as usize {
                for nx in 0..nw as usize {
                    let (sx, sy) = if deg == 90 {
                        (ny, hu - 1 - nx)
                    } else {
                        (wu - 1 - ny, nx)
                    };
                    let si = (sy * wu + sx) * 3;
                    let di = (ny * nw as usize + nx) * 3;
                    out[di..di + 3].copy_from_slice(&rgb[si..si + 3]);
                }
            }
            (nw, nh)
        }
        180 => {
            out.clear();
            out.resize(rgb.len(), 0);
            for ny in 0..hu {
                for nx in 0..wu {
                    let si = ((hu - 1 - ny) * wu + (wu - 1 - nx)) * 3;
                    let di = (ny * wu + nx) * 3;
                    out[di..di + 3].copy_from_slice(&rgb[si..si + 3]);
                }
            }
            (w, h)
        }
        _ => {
            out.clear();
            out.extend_from_slice(rgb);
            (w, h)
        }
    }
}

/// Поворот RGBA-буфера (превью) по часовой стрелке на 0/90/180/270 градусов.
pub fn rotate_rgba(rgba: &[u8], w: u32, h: u32, deg: u32) -> (Vec<u8>, u32, u32) {
    let deg = deg % 360;
    let (wu, hu) = (w as usize, h as usize);
    match deg {
        90 | 270 => {
            let (nw, nh) = (h, w);
            let mut out = vec![0u8; nw as usize * nh as usize * 4];
            for ny in 0..nh as usize {
                for nx in 0..nw as usize {
                    let (sx, sy) = if deg == 90 {
                        (ny, hu - 1 - nx)
                    } else {
                        (wu - 1 - ny, nx)
                    };
                    let si = (sy * wu + sx) * 4;
                    let di = (ny * nw as usize + nx) * 4;
                    out[di..di + 4].copy_from_slice(&rgba[si..si + 4]);
                }
            }
            (out, nw, nh)
        }
        180 => {
            let mut out = vec![0u8; rgba.len()];
            for ny in 0..hu {
                for nx in 0..wu {
                    let si = ((hu - 1 - ny) * wu + (wu - 1 - nx)) * 4;
                    let di = (ny * wu + nx) * 4;
                    out[di..di + 4].copy_from_slice(&rgba[si..si + 4]);
                }
            }
            (out, w, h)
        }
        _ => (rgba.to_vec(), w, h),
    }
}

/// Уменьшить RGB до ширины не больше max_w и упаковать в RGBA для Slint.
pub fn downscale_rgba(rgb: &[u8], w: u32, h: u32, max_w: u32) -> (Vec<u8>, u32, u32) {
    let step = (w + max_w - 1) / max_w.max(1);
    let step = step.max(1);
    let ow = (w / step).max(1);
    let oh = (h / step).max(1);
    let mut out = vec![0u8; (ow * oh * 4) as usize];
    for y in 0..oh {
        let sy = (y * step).min(h.saturating_sub(1)) as usize;
        for x in 0..ow {
            let sx = (x * step).min(w.saturating_sub(1)) as usize;
            let si = (sy * w as usize + sx) * 3;
            let di = ((y * ow + x) * 4) as usize;
            out[di] = rgb[si];
            out[di + 1] = rgb[si + 1];
            out[di + 2] = rgb[si + 2];
            out[di + 3] = 255;
        }
    }
    (out, ow, oh)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Кадр 3×2, у каждого пикселя свой цвет: значение = индекс пикселя.
    fn sample_rgb() -> (Vec<u8>, u32, u32) {
        let mut rgb = Vec::new();
        for i in 0..6u8 {
            rgb.extend_from_slice(&[i, 0, 0]);
        }
        (rgb, 3, 2)
    }

    fn pixel_rgb(buf: &[u8], w: u32, x: u32, y: u32) -> u8 {
        buf[((y * w + x) * 3) as usize]
    }

    #[test]
    fn rotate_rgb_zero_is_identity_copy() {
        let (rgb, w, h) = sample_rgb();
        let (out, ow, oh) = rotate_rgb(&rgb, w, h, 0);
        assert_eq!((ow, oh), (3, 2));
        assert_eq!(out, rgb);
        let (out360, _, _) = rotate_rgb(&rgb, w, h, 360);
        assert_eq!(out360, rgb);
    }

    #[test]
    fn rotate_rgb_into_reuses_buffer_without_reallocation() {
        let (rgb, w, h) = (vec![9u8; 640 * 480 * 3], 640u32, 480u32);
        let mut out = Vec::new();
        let (nw, nh) = rotate_rgb_into(&rgb, w, h, 90, &mut out);
        assert_eq!((nw, nh), (480, 640));
        assert_eq!(out, rotate_rgb(&rgb, w, h, 90).0);
        let cap = out.capacity();
        let ptr = out.as_ptr();

        // Второй и третий кадры идут в тот же буфер: ни новой ёмкости, ни нового адреса.
        for _ in 0..3 {
            let (nw, nh) = rotate_rgb_into(&rgb, w, h, 90, &mut out);
            assert_eq!((nw, nh), (480, 640));
            assert_eq!(out.capacity(), cap, "буфер не перевыделяется");
            assert_eq!(out.as_ptr(), ptr, "адрес буфера тот же");
        }
        // Другой поворот в тот же буфер тоже без новой ёмкости (кадр меньше).
        let (nw, nh) = rotate_rgb_into(&rgb, w, h, 180, &mut out);
        assert_eq!((nw, nh), (640, 480));
        assert_eq!(out.capacity(), cap);
    }

    #[test]
    fn rotate_rgb_90_maps_pixels_clockwise() {
        let (rgb, w, h) = sample_rgb();
        let (out, ow, oh) = rotate_rgb(&rgb, w, h, 90);
        assert_eq!((ow, oh), (2, 3), "стороны меняются местами");
        // Верхний левый угол становится верхним правым.
        assert_eq!(pixel_rgb(&out, ow, 1, 0), pixel_rgb(&rgb, w, 0, 0));
        assert_eq!(pixel_rgb(&out, ow, 0, 0), pixel_rgb(&rgb, w, 0, 1));
        assert_eq!(pixel_rgb(&out, ow, 1, 2), pixel_rgb(&rgb, w, 2, 0));
    }

    #[test]
    fn rotate_rgb_180_and_270() {
        let (rgb, w, h) = sample_rgb();
        let (o180, w180, h180) = rotate_rgb(&rgb, w, h, 180);
        assert_eq!((w180, h180), (3, 2));
        assert_eq!(pixel_rgb(&o180, w180, 0, 0), pixel_rgb(&rgb, w, 2, 1));
        let (o270, w270, h270) = rotate_rgb(&rgb, w, h, 270);
        assert_eq!((w270, h270), (2, 3));
        assert_eq!(pixel_rgb(&o270, w270, 0, 0), pixel_rgb(&rgb, w, 2, 0));
    }

    #[test]
    fn rotate_rgb_90_then_270_restores_frame() {
        let (rgb, w, h) = sample_rgb();
        let (once, w1, h1) = rotate_rgb(&rgb, w, h, 90);
        let (back, w2, h2) = rotate_rgb(&once, w1, h1, 270);
        assert_eq!((w2, h2), (w, h));
        assert_eq!(back, rgb);
    }

    #[test]
    fn rotate_rgba_roundtrip_and_alpha() {
        let mut rgba = Vec::new();
        for i in 0..6u8 {
            rgba.extend_from_slice(&[i, 1, 2, 255]);
        }
        let (o90, w90, h90) = rotate_rgba(&rgba, 3, 2, 90);
        assert_eq!((w90, h90), (2, 3));
        assert_eq!(o90[((0 * w90 + 1) * 4) as usize], 0, "пиксель (0,0) ушёл вправо");
        assert!(o90.chunks(4).all(|p| p[3] == 255), "альфа не портится");
        let (back, wb, hb) = rotate_rgba(&o90, w90, h90, 270);
        assert_eq!((wb, hb), (3, 2));
        assert_eq!(back, rgba);
    }

    #[test]
    fn downscale_rgba_limits_width_and_fills_alpha() {
        let (rgb, w, h) = (vec![7u8; 1200 * 600 * 3], 1200u32, 600u32);
        let (out, ow, oh) = downscale_rgba(&rgb, w, h, 480);
        assert!(ow <= 480, "ширина превью не больше 480: {ow}");
        assert!(oh <= 300, "высота сохраняет пропорции: {oh}");
        assert_eq!(out.len(), (ow * oh * 4) as usize);
        assert!(out.chunks(4).all(|p| p[3] == 255));
    }
}
