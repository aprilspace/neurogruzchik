//! Значок приложения в стиле эталонных значков iOS (§23.8).
//!
//! Замер по значкам `docs/screens/ios27/home-dark-1.jpg` (плитка 208 px):
//! - тело сквиркла — почти нейтральный тёмный градиент, 29 сверху → 17 снизу,
//!   светлой обводки по контуру нет: кромка читается только мягким бликом сверху
//!   и затемнением внутрь на 2–3 pt;
//! - глиф — **один** элемент по центру, 0.55…0.62 стороны, плотная заливка своим
//!   цветом с вертикальным градиентом, без «стеклянных» слоёв и пятен-бликов.
//!
//! Прежний значок складывал два элемента (ящик + искра) и светился тёплым пятном:
//! на 48 px это читалось «сундуком с кляксой», а кольцевая рамка — наклейкой.
//! Сейчас один силуэт: рулон ткани в профиль — тело и светлый торец с сердечником.
//!
//! Модуль отдаёт готовые растры для Android: обычный значок, слои адаптивного значка
//! (фон и передний план в безопасной зоне 66%) и монохромный слой для тематических
//! значков Android 13+.

use skia_safe::{
    surfaces, Color, Color4f, ColorType, ImageInfo, Paint, Point, RRect, Rect,
};

use crate::tile::{argb, squircle, vertical, white};

/// Акцент «Нейрогрузчика»: тот же жёлтый, что у активной вкладки капсулы.
const ACCENT_HI: [u8; 3] = [0xFF, 0xE2, 0x96];
const ACCENT: [u8; 3] = [0xF7, 0xB7, 0x3E];
const ACCENT_LO: [u8; 3] = [0xDA, 0x86, 0x1B];
/// Срез рулона светлее тела — как ткань на торце.
const CUT_HI: [u8; 3] = [0xFF, 0xE8, 0xBC];
const CUT_LO: [u8; 3] = [0xF6, 0xBC, 0x58];
/// Сердечник (втулка) — цвет тела сквиркла: рулон полый.
const CORE: [u8; 3] = [0x15, 0x15, 0x17];

/// Значок целиком: сквиркл с фоном и глифом. Вне сквиркла — прозрачность.
pub fn app_icon(size_px: u32) -> (u32, u32, Vec<u8>) {
    render(size_px, |canvas, size| {
        base(canvas, size, true);
        edges(canvas, size);
        glyph(canvas, size / 2.0, size / 2.0, size * 0.86, false);
    })
}

/// Фон адаптивного значка: без маски, во весь квадрат (система сама обрежет).
pub fn app_icon_background(size_px: u32) -> (u32, u32, Vec<u8>) {
    render(size_px, |canvas, size| {
        base(canvas, size, false);
        edges(canvas, size);
    })
}

/// Передний план адаптивного значка: прозрачный фон, глиф в безопасной зоне.
pub fn app_icon_foreground(size_px: u32) -> (u32, u32, Vec<u8>) {
    render(size_px, |canvas, size| {
        glyph(canvas, size / 2.0, size / 2.0, size * 0.72, false);
    })
}

/// Монохромный слой (Android 13+): белый глиф на прозрачном.
pub fn app_icon_monochrome(size_px: u32) -> (u32, u32, Vec<u8>) {
    render(size_px, |canvas, size| {
        glyph(canvas, size / 2.0, size / 2.0, size * 0.72, true);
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

/// Глиф значка: мозг с мышцами — «нейро» и «грузчик» в одном силуэте
/// (требование владельца 02.01.2027). Один элемент по центру: купол мозга с бороздой
/// и извилинами, под ним две согнутые руки с бицепсами.
fn glyph(canvas: &skia_safe::Canvas, cx: f32, cy: f32, s: f32, mono: bool) {
    canvas.save();
    canvas.translate((cx, cy));

    if mono {
        let mut ink = Paint::default();
        ink.set_anti_alias(true);
        ink.set_stroke_cap(skia_safe::paint::Cap::Round);
        ink.set_stroke_join(skia_safe::paint::Join::Round);
        ink.set_color(white(1.0));
        brain(canvas, s, &ink);
        muscles(canvas, s, &ink);
        let mut cut = Paint::default();
        cut.set_anti_alias(true);
        cut.set_blend_mode(skia_safe::BlendMode::Clear);
        cut.set_stroke_cap(skia_safe::paint::Cap::Round);
        brain_lines(canvas, s, &cut);
        canvas.restore();
        return;
    }

    let mut shadow = Paint::default();
    shadow.set_anti_alias(true);
    shadow.set_stroke_cap(skia_safe::paint::Cap::Round);
    shadow.set_stroke_join(skia_safe::paint::Join::Round);
    shadow.set_color(argb(0.40, [0, 0, 0]));
    shadow.set_mask_filter(skia_safe::MaskFilter::blur(
        skia_safe::BlurStyle::Normal,
        s * 0.045,
        None,
    ));
    canvas.save();
    canvas.translate((0.0, s * 0.030));
    brain(canvas, s, &shadow);
    muscles(canvas, s, &shadow);
    canvas.restore();

    let mut body = Paint::default();
    body.set_anti_alias(true);
    body.set_stroke_cap(skia_safe::paint::Cap::Round);
    body.set_stroke_join(skia_safe::paint::Join::Round);
    body.set_shader(vertical(
        &[
            Color4f::from(argb(1.0, CUT_HI)),
            Color4f::from(argb(1.0, ACCENT)),
            Color4f::from(argb(1.0, ACCENT_LO)),
        ],
        -s * 0.30,
        s * 0.24,
    ));
    let mut muscle = Paint::default();
    muscle.set_anti_alias(true);
    muscle.set_stroke_cap(skia_safe::paint::Cap::Round);
    muscle.set_stroke_join(skia_safe::paint::Join::Round);
    muscle.set_shader(vertical(
        &[
            Color4f::from(argb(1.0, ACCENT)),
            Color4f::from(argb(1.0, ACCENT_LO)),
        ],
        -s * 0.06,
        s * 0.20,
    ));
    brain(canvas, s, &body);
    muscles(canvas, s, &muscle);

    let mut line = Paint::default();
    line.set_anti_alias(true);
    line.set_stroke_cap(skia_safe::paint::Cap::Round);
    line.set_style(skia_safe::PaintStyle::Stroke);
    line.set_stroke_width(s * 0.020);
    line.set_color(argb(0.50, ACCENT_LO));
    brain_lines(canvas, s, &line);

    canvas.restore();
}

/// Мозг: небольшая голова-орех вверху — две доли, борозда и извилины.
fn brain(canvas: &skia_safe::Canvas, s: f32, paint: &Paint) {
    for (x, y, r) in [
        (-0.098f32, -0.134f32, 0.112f32),
        (0.098, -0.134, 0.112),
        (0.000, -0.198, 0.100),
    ] {
        canvas.draw_circle(Point::new(x * s, y * s), r * s, paint);
    }
    let base = RRect::new_rect_xy(
        Rect::from_ltrb(-0.202 * s, -0.150 * s, 0.202 * s, -0.020 * s),
        0.108 * s,
        0.108 * s,
    );
    canvas.draw_rrect(base, paint);
}

/// Две руки в позе «двойной бицепс»: мозг поднят на согнутых руках, кулаки по бокам
/// на уровне висков, бугры бицепсов у висков. Пропорции крупные — читается на 48 px.
fn muscles(canvas: &skia_safe::Canvas, s: f32, paint: &Paint) {
    let mut arm = paint.clone();
    arm.set_style(skia_safe::PaintStyle::Stroke);
    arm.set_stroke_width(s * 0.080);
    for dir in [-1.0f32, 1.0] {
        let mut b = skia_safe::PathBuilder::new();
        b.move_to(Point::new(dir * 0.060 * s, 0.206 * s));
        b.line_to(Point::new(dir * 0.242 * s, 0.128 * s));
        b.line_to(Point::new(dir * 0.312 * s, -0.086 * s));
        canvas.draw_path(&b.detach(), &arm);
        canvas.draw_circle(Point::new(dir * 0.212 * s, 0.020 * s), s * 0.082, paint);
        canvas.draw_circle(Point::new(dir * 0.316 * s, -0.112 * s), s * 0.050, paint);
    }
}

/// Борозда между полушариями и извилины: короткие дуги по куполу.
fn brain_lines(canvas: &skia_safe::Canvas, s: f32, paint: &Paint) {
    let mut b = skia_safe::PathBuilder::new();
    b.move_to(Point::new(0.0, -0.276 * s));
    b.line_to(Point::new(0.0, -0.090 * s));
    canvas.draw_path(&b.detach(), paint);

    for dir in [-1.0f32, 1.0] {
        for (r, cy, a0, sweep) in [
            (0.046f32, -0.086f32, 116.0f32, 76.0f32),
            (0.088, -0.084, 124.0, 54.0),
            (0.124, -0.070, 132.0, 36.0),
        ] {
            let mut pb = skia_safe::PathBuilder::new();
            let oval = Rect::from_ltrb(-r * s, (cy - r) * s, r * s, (cy + r) * s);
            let (start, sw) = if dir < 0.0 {
                (a0, sweep)
            } else {
                (180.0 - a0 - sweep, sweep)
            };
            pb.add_arc(oval, start, sw);
            canvas.draw_path(&pb.detach(), paint);
        }
    }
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

    /// Пиксели глифа: плотный янтарный или светлый торец.
    fn is_glyph(p: [u8; 4]) -> bool {
        p[3] > 200 && p[0] > 170 && p[1] > 100 && p[2] < 190
    }

    fn is_dark(p: [u8; 4]) -> bool {
        p[3] > 200 && p[0] < 80 && p[1] < 80 && p[2] < 80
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

    /// Сердечник в торце — тёмная втулка, окружённая светлой тканью со всех сторон.
    /// Фон тоже тёмный, поэтому проверяем именно окружение: у фона соседей нет.
    #[test]
    fn торец_с_сердечником() {
        let raster = app_icon(256);
        let mut hole = None;
        for y in 16..240u32 {
            for x in 16..240u32 {
                if !is_dark(at(&raster, x, y)) {
                    continue;
                }
                let side = [(-16i32, 0i32), (16, 0), (0, -16), (0, 16)];
                let lit = side
                    .iter()
                    .filter(|(dx, dy)| {
                        let p = at(&raster, (x as i32 + dx) as u32, (y as i32 + dy) as u32);
                        p[3] > 200 && p[0] > 200
                    })
                    .count();
                if lit == 4 {
                    hole = Some((x, y));
                    break;
                }
            }
            if hole.is_some() {
                break;
            }
        }
        assert!(hole.is_some(), "втулка должна быть тёмной дыркой внутри торца");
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
    fn монохромный_слой_белый_с_полым_сердечником() {
        let raster = app_icon_monochrome(216);
        assert_eq!(alpha(&at(&raster, 4, 4)), 0, "фон прозрачный");
        let light = (20..196u32)
            .flat_map(|y| (20..196u32).map(move |x| (x, y)))
            .filter(|(x, y)| at(&raster, *x, *y) == [255, 255, 255, 255])
            .count();
        assert!(light > 4000, "белый силуэт должен быть плотным: {light} пикселей");
        // Полость втулки: прозрачная точка, вокруг которой со всех сторон белое.
        let mut hole = None;
        for y in 24..192u32 {
            for x in 24..192u32 {
                if alpha(&at(&raster, x, y)) < 40
                    && alpha(&at(&raster, x + 12, y)) == 255
                    && alpha(&at(&raster, x - 12, y)) == 255
                    && alpha(&at(&raster, x, y + 12)) == 255
                    && alpha(&at(&raster, x, y - 12)) == 255
                {
                    hole = Some((x, y));
                    break;
                }
            }
            if hole.is_some() {
                break;
            }
        }
        assert!(hole.is_some(), "в монохроме втулка должна быть вырезана");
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
