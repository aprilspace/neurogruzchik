//! Значок приложения в стиле эталонных значков iOS (§23.8).
//!
//! Замер по значкам `docs/screens/ios27/home-dark-1.jpg` (плитка 208 px):
//! - тело сквиркла — почти нейтральный тёмный градиент, 29 сверху → 17 снизу,
//!   светлой обводки по контуру нет: кромка читается только мягким бликом сверху
//!   и затемнением внутрь на 2–3 pt;
//! - глиф — **один** элемент по центру, 0.55…0.62 стороны, плотная заливка своим
//!   цветом с вертикальным градиентом, без «стеклянных» слоёв и пятен-бликов.
//!
//! Глиф — мозг: две доли из долей-кругов и извилины-борозды. Цвет розовый, как у
//! «Здоровья» в эталоне: на тёмном теле читается сразу, а жёлтый акцент остаётся
//! за капсулой и кнопкой «Добавить ролик».
//!
//! Модуль отдаёт готовые растры для Android: обычный значок, слои адаптивного значка
//! (фон и передний план в безопасной зоне 66%) и монохромный слой для тематических
//! значков Android 13+.

use skia_safe::{
    surfaces, Color, Color4f, ColorType, ImageInfo, Paint, PaintStyle, Path, PathBuilder, Point,
    Rect,
};

use crate::tile::{argb, squircle, vertical, white};

/// Мозг: светлая макушка, плотная середина, тёмное основание — как градиенты
/// эталонных значков (у «Здоровья» сердце так же темнеет книзу).
const BRAIN_HI: [u8; 3] = [0xFF, 0xB6, 0xC8];
const BRAIN: [u8; 3] = [0xF2, 0x6D, 0x8F];
const BRAIN_LO: [u8; 3] = [0xBE, 0x3C, 0x66];
/// Борозда: тёмный розовый, а не чёрный — иначе знак рассыпается на куски.
const BRAIN_FOLD: [u8; 3] = [0x8C, 0x24, 0x46];

/// Значок целиком: сквиркл с фоном и глифом. Вне сквиркла — прозрачность.
pub fn app_icon(size_px: u32) -> (u32, u32, Vec<u8>) {
    render(size_px, |canvas, size| {
        base(canvas, size, true);
        edges(canvas, size);
        glyph(canvas, size / 2.0, size / 2.0, size * 0.86, false, true);
    })
}

/// Фон адаптивного значка: без маски, во весь квадрат (система сама обрежет).
pub fn app_icon_background(size_px: u32) -> (u32, u32, Vec<u8>) {
    render(size_px, |canvas, size| {
        base(canvas, size, false);
        edges(canvas, size);
    })
}

/// Передний план адаптивного значка: прозрачный фон, глиф в безопасной зоне 66%.
pub fn app_icon_foreground(size_px: u32) -> (u32, u32, Vec<u8>) {
    render(size_px, |canvas, size| {
        glyph(canvas, size / 2.0, size / 2.0, size * 0.70, false, false);
    })
}

/// Монохромный слой (Android 13+): белый глиф на прозрачном.
pub fn app_icon_monochrome(size_px: u32) -> (u32, u32, Vec<u8>) {
    render(size_px, |canvas, size| {
        glyph(canvas, size / 2.0, size / 2.0, size * 0.70, true, false);
    })
}

fn render(size_px: u32, draw: impl FnOnce(&skia_safe::Canvas, f32)) -> (u32, u32, Vec<u8>) {
    let size = size_px.clamp(16, 2048);
    let info = ImageInfo::new(
        (size as i32, size as i32),
        ColorType::RGBA8888,
        skia_safe::AlphaType::Premul,
        None,
    );
    let mut surface = surfaces::raster(&info, None, None).expect("растровая поверхность");
    let canvas = surface.canvas();
    canvas.clear(Color::TRANSPARENT);
    draw(canvas, size as f32);
    let mut out = vec![0u8; (size * size * 4) as usize];
    let ok = surface.read_pixels(&info, &mut out, (size * 4) as usize, (0, 0));
    assert!(ok, "чтение пикселей значка");
    (size, size, out)
}

/// Тело сквиркла: вертикальный градиент 29 → 23 → 17 по замеру эталонных значков.
fn base(canvas: &skia_safe::Canvas, size: f32, masked: bool) {
    let mut paint = Paint::default();
    paint.set_anti_alias(true);
    paint.set_shader(vertical(
        &[
            Color4f::from(argb(1.0, [0x1E, 0x1F, 0x21])),
            Color4f::from(argb(1.0, [0x14, 0x15, 0x17])),
            Color4f::from(argb(1.0, [0x0F, 0x0F, 0x11])),
        ],
        0.0,
        size,
    ));
    if masked {
        canvas.draw_path(&squircle(size, 0.0), &paint);
    } else {
        canvas.draw_rect(Rect::from_wh(size, size), &paint);
    }
}

/// Кромка значка по эталону: мягкий блик сверху (пик +22 единицы, гаснет к 30%
/// высоты) и затемнение внутрь. Кольцевой светлой обводки нет — у эталонных значков
/// её тоже нет, а на 48 px она читалась наклейкой.
fn edges(canvas: &skia_safe::Canvas, size: f32) {
    let px = size / 200.0;

    let mut sheen = Paint::default();
    sheen.set_shader(vertical(
        &[Color4f::from(white(0.105)), Color4f::from(white(0.0))],
        0.0,
        size * 0.30,
    ));
    canvas.save();
    canvas.clip_path(&squircle(size, 0.0), skia_safe::ClipOp::Intersect, true);
    canvas.draw_rect(Rect::from_wh(size, size), &sheen);

    // Тело темнеет к краю на 20 единиц за ~2.5 pt: знак «вставлен» в стекло.
    // Обводка, а не заливка: заливка гасила весь значок.
    let mut shade = Paint::default();
    shade.set_anti_alias(true);
    shade.set_style(skia_safe::PaintStyle::Stroke);
    shade.set_stroke_width(4.0 * px);
    shade.set_color(argb(0.55, [0, 0, 0]));
    shade.set_mask_filter(skia_safe::MaskFilter::blur(
        skia_safe::BlurStyle::Normal,
        2.6 * px,
        None,
    ));
    canvas.draw_path(&squircle(size, 2.4 * px), &shade);
    canvas.restore();
}

/// Глиф значка: мозг. Доли собраны из кругов (волнистый верх читается как
/// извилины уже на 48 px), внутри — борозды и центральная щель.
fn glyph(canvas: &skia_safe::Canvas, cx: f32, cy: f32, s: f32, mono: bool, shadow: bool) {
    canvas.save();
    canvas.translate((cx, cy));
    canvas.scale((s, s));
    let body = brain_body();
    let folds = brain_folds();

    if mono {
        let mut ink = Paint::default();
        ink.set_anti_alias(true);
        ink.set_color(white(1.0));
        canvas.draw_path(&body, &ink);
        let mut cut = Paint::default();
        cut.set_anti_alias(true);
        cut.set_style(PaintStyle::Stroke);
        cut.set_stroke_width(0.030);
        cut.set_stroke_cap(skia_safe::paint::Cap::Round);
        cut.set_blend_mode(skia_safe::BlendMode::Clear);
        canvas.draw_path(&folds, &cut);
        canvas.restore();
        return;
    }

    // Тень под мозгом: у эталонных значков глиф лежит на теле с мягкой тенью.
    // В слое адаптивного значка тени нет — её размытие выходит за безопасную зону.
    if shadow {
        let mut shade = Paint::default();
        shade.set_anti_alias(true);
        shade.set_color(argb(0.45, [0, 0, 0]));
        shade.set_mask_filter(skia_safe::MaskFilter::blur(
            skia_safe::BlurStyle::Normal,
            0.045,
            None,
        ));
        canvas.save();
        canvas.translate((0.0, 0.035));
        canvas.draw_path(&body, &shade);
        canvas.restore();
    }

    let mut fill = Paint::default();
    fill.set_anti_alias(true);
    fill.set_shader(vertical(
        &[
            Color4f::from(argb(1.0, BRAIN_HI)),
            Color4f::from(argb(1.0, BRAIN)),
            Color4f::from(argb(1.0, BRAIN_LO)),
        ],
        -0.40,
        0.40,
    ));
    canvas.draw_path(&body, &fill);

    // Борозды — только внутри силуэта: снаружи они бы висели в воздухе.
    canvas.save();
    canvas.clip_path(&body, skia_safe::ClipOp::Intersect, true);
    let mut groove = Paint::default();
    groove.set_anti_alias(true);
    groove.set_style(PaintStyle::Stroke);
    groove.set_stroke_width(0.032);
    groove.set_stroke_cap(skia_safe::paint::Cap::Round);
    groove.set_color(argb(0.50, BRAIN_FOLD));
    canvas.draw_path(&folds, &groove);

    // Блик сверху-слева: мягкое светлое пятно, как у эталонных значков.
    let mut sheen = Paint::default();
    sheen.set_anti_alias(true);
    sheen.set_color(white(0.16));
    sheen.set_mask_filter(skia_safe::MaskFilter::blur(
        skia_safe::BlurStyle::Normal,
        0.07,
        None,
    ));
    canvas.draw_oval(Rect::from_xywh(-0.34, -0.44, 0.56, 0.34), &sheen);
    canvas.restore();

    canvas.restore();
}

/// Силуэт мозга в долях стороны глифа: девять долей-кругов, мозжечок и ствол.
/// Все обводы по часовой стрелке — при заливке они складываются в один силуэт.
fn brain_body() -> Path {
    let lobes = [
        (-0.185, -0.075, 0.215),
        (0.185, -0.075, 0.215),
        (0.0, -0.160, 0.200),
        (-0.145, 0.105, 0.200),
        (0.145, 0.105, 0.200),
        (0.0, 0.060, 0.235),
        (-0.250, 0.040, 0.165),
        (0.250, 0.040, 0.165),
        (0.160, 0.255, 0.105),
    ];
    let mut b = PathBuilder::new();
    for (x, y, r) in lobes {
        b.add_oval(
            Rect::from_xywh(x - r, y - r, 2.0 * r, 2.0 * r),
            Some(skia_safe::PathDirection::CW),
            0,
        );
    }
    b.add_oval(
        Rect::from_xywh(0.005, 0.185, 0.135, 0.155),
        Some(skia_safe::PathDirection::CW),
        0,
    );
    b.detach()
}

/// Извилины: центральная щель и по три борозды в каждой доле.
fn brain_folds() -> Path {
    let mut b = PathBuilder::new();
    b.move_to(Point::new(0.0, -0.31));
    b.cubic_to(
        Point::new(0.035, -0.19),
        Point::new(-0.035, -0.02),
        Point::new(0.005, 0.13),
    );
    for side in [-1.0f32, 1.0] {
        b.move_to(Point::new(side * 0.36, -0.12));
        b.cubic_to(
            Point::new(side * 0.28, -0.26),
            Point::new(side * 0.14, -0.28),
            Point::new(side * 0.06, -0.20),
        );
        b.move_to(Point::new(side * 0.40, 0.06));
        b.cubic_to(
            Point::new(side * 0.30, 0.16),
            Point::new(side * 0.18, 0.14),
            Point::new(side * 0.10, 0.20),
        );
        b.move_to(Point::new(side * 0.22, -0.02));
        b.cubic_to(
            Point::new(side * 0.14, 0.02),
            Point::new(side * 0.16, 0.10),
            Point::new(side * 0.26, 0.12),
        );
        b.move_to(Point::new(side * 0.13, -0.30));
        b.cubic_to(
            Point::new(side * 0.20, -0.24),
            Point::new(side * 0.26, -0.20),
            Point::new(side * 0.31, -0.24),
        );
    }
    b.detach()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alpha(px: &[u8]) -> u8 {
        px[3]
    }

    fn at(raster: &(u32, u32, Vec<u8>), x: u32, y: u32) -> [u8; 4] {
        let (w, _, data) = raster;
        let i = ((y * w + x) * 4) as usize;
        [data[i], data[i + 1], data[i + 2], data[i + 3]]
    }

    #[test]
    fn значок_имеет_заданный_размер() {
        for size in [48, 96, 192, 512] {
            let (w, h, data) = app_icon(size);
            assert_eq!((w, h), (size, size));
            assert_eq!(data.len(), (size * size * 4) as usize);
        }
    }

    #[test]
    fn угол_значка_прозрачен_а_центр_плотный() {
        let raster = app_icon(192);
        assert_eq!(alpha(&at(&raster, 1, 1)), 0, "угол вне сквиркла");
        assert_eq!(alpha(&at(&raster, 96, 8)), 255, "верх по центру — тело сквиркла");
    }

    /// Пиксели глифа: розовый мозг — красного заметно больше зелёного.
    fn is_glyph(p: [u8; 4]) -> bool {
        p[3] > 200 && p[0] > 150 && p[2] > 80 && p[0] as i16 - p[1] as i16 > 40
    }

    fn glyph_mask(raster: &(u32, u32, Vec<u8>)) -> (u32, u32, u32, u32, usize) {
        let (w, h, _) = *raster;
        let (mut x0, mut y0, mut x1, mut y1, mut n) = (w, h, 0u32, 0u32, 0usize);
        for y in 0..h {
            for x in 0..w {
                if is_glyph(at(raster, x, y)) {
                    x0 = x0.min(x);
                    y0 = y0.min(y);
                    x1 = x1.max(x);
                    y1 = y1.max(y);
                    n += 1;
                }
            }
        }
        (x0, y0, x1, y1, n)
    }

    /// Один элемент по центру: глиф один (одна связная область янтаря), стоит
    /// по центру сквиркла и занимает 0.55…0.70 его стороны. Второго элемента нет.
    #[test]
    fn глиф_один_и_по_центру() {
        let raster = app_icon(256);
        let (x0, y0, x1, y1, n) = glyph_mask(&raster);
        assert!(n > 2000, "глиф должен быть плотным: {n} пикселей");
        let (cx, cy) = ((x0 + x1) as f32 / 2.0, (y0 + y1) as f32 / 2.0);
        assert!(
            (cx - 128.0).abs() < 8.0 && (cy - 128.0).abs() < 8.0,
            "центр глифа ({cx},{cy}) должен совпадать с центром значка"
        );
        let side = ((x1 - x0).max(y1 - y0)) as f32;
        let share = side / 256.0;
        assert!(
            (0.50..=0.72).contains(&share),
            "глиф занимает {share:.2} стороны — как у эталонных значков (0.55…0.70)"
        );
        // Углы сквиркла — фон: второго элемента (искры) там нет.
        for (x, y) in [(64u32, 64u32), (192, 64), (64, 192), (192, 192)] {
            let bg = at(&raster, x, y);
            assert!(
                bg[0] < 70 && bg[1] < 70 && bg[2] < 70,
                "в ({x},{y}) должен быть фон, а не второй элемент: {bg:?}"
            );
        }
        // Выше и ниже глифа — фон, а не «клякса» свечения.
        let above = at(&raster, 128, (y0 - 12).max(0));
        assert!(above[0] < 70 && above[1] < 70, "над глифом фон {above:?}");
    }

    /// Извилины: поперёк середины мозга яркость проседает — борозды видны,
    /// и центральная щель идёт по центру значка.
    #[test]
    fn извилины_видны_и_по_центру() {
        let raster = app_icon(256);
        let row = 108u32;
        let luma = |p: [u8; 4]| 0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32;
        let mut lo = (f32::MAX, 0u32);
        let mut hi = 0.0f32;
        for x in 60..196u32 {
            let l = luma(at(&raster, x, row));
            hi = hi.max(l);
            if l < lo.0 {
                lo = (l, x);
            }
        }
        assert!(
            hi - lo.0 > 22.0,
            "борозд не видно: перепад {:.1} по строке {row}",
            hi - lo.0
        );
        assert!(
            (lo.1 as i32 - 128).abs() <= 16,
            "центральная щель смещена: самая тёмная точка x={}",
            lo.1
        );
    }

    #[test]
    fn передний_план_в_безопасной_зоне() {
        let (w, _, data) = app_icon_foreground(432);
        let safe_lo = 432.0 * (0.5 - 0.66 / 2.0);
        let safe_hi = 432.0 * (0.5 + 0.66 / 2.0);
        for y in 0..432 {
            for x in 0..432 {
                let i = ((y * w + x) * 4) as usize;
                if data[i + 3] > 8 {
                    let (fx, fy) = (x as f32, y as f32);
                    assert!(
                        fx >= safe_lo && fx <= safe_hi && fy >= safe_lo && fy <= safe_hi,
                        "пиксель ({x},{y}) вне безопасной зоны 66%"
                    );
                }
            }
        }
    }

    #[test]
    fn монохромный_слой_белый_с_вырезанными_бороздами() {
        let raster = app_icon_monochrome(216);
        assert_eq!(alpha(&at(&raster, 4, 4)), 0, "фон прозрачный");
        let light = (20..196u32)
            .flat_map(|y| (20..196u32).map(move |x| (x, y)))
            .filter(|(x, y)| at(&raster, *x, *y) == [255, 255, 255, 255])
            .count();
        assert!(light > 4000, "белый силуэт должен быть плотным: {light} пикселей");
        // Борозда: прозрачная точка, вокруг которой со всех сторон белое.
        let mut groove = None;
        for y in 24..192u32 {
            for x in 24..192u32 {
                if alpha(&at(&raster, x, y)) < 40
                    && alpha(&at(&raster, x + 8, y)) == 255
                    && alpha(&at(&raster, x - 8, y)) == 255
                    && alpha(&at(&raster, x, y + 8)) == 255
                    && alpha(&at(&raster, x, y - 8)) == 255
                {
                    groove = Some((x, y));
                    break;
                }
            }
            if groove.is_some() {
                break;
            }
        }
        assert!(groove.is_some(), "в монохроме борозды должны быть вырезаны");
    }

    #[test]
    fn слои_адаптивного_значка_одного_размера() {
        for size in [108, 162, 216, 324, 432] {
            assert_eq!(app_icon_background(size).0, size);
            assert_eq!(app_icon_foreground(size).0, size);
            assert_eq!(app_icon_monochrome(size).0, size);
        }
    }
}
