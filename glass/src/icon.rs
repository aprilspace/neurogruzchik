//! Значок приложения в стиле значков эталонных скриншотов iOS (§23.8).
//!
//! Эталонные значки (док `home-dark-1.jpg`): почти чёрный сквиркл, один яркий глиф
//! с вертикальным градиентом, волосяной блик сверху, тело темнеет к краю. Никаких
//! светлых колец по контуру и никаких «наклеек» с рамкой.
//!
//! Модуль отдаёт готовые растры для Android: обычный значок, слои адаптивного значка
//! (фон и передний план в безопасной зоне 66%) и монохромный слой для тематических
//! значков Android 13+.

use skia_safe::{
    surfaces, Color, Color4f, ColorType, ImageInfo, Paint, PaintStyle, Point,
    RRect, Rect, TileMode,
};

use crate::tile::{argb, squircle, vertical, white};

/// Акцент «Нейрогрузчика»: тот же жёлтый, что у активной вкладки капсулы.
const ACCENT_HI: [u8; 3] = [0xFF, 0xDA, 0x7C];
const ACCENT: [u8; 3] = [0xF7, 0xB7, 0x3E];
const ACCENT_LO: [u8; 3] = [0xDE, 0x89, 0x1C];

/// Значок целиком: сквиркл с фоном и глифом. Вне сквиркла — прозрачность.
pub fn app_icon(size_px: u32) -> (u32, u32, Vec<u8>) {
    render(size_px, |canvas, size| {
        base(canvas, size, true);
        glow(canvas, size, 0.55);
        glyph(canvas, size / 2.0, size / 2.0, size * 0.72, false);
        edges(canvas, size);
    })
}

/// Фон адаптивного значка: без маски, во весь квадрат (система сама обрежет).
pub fn app_icon_background(size_px: u32) -> (u32, u32, Vec<u8>) {
    render(size_px, |canvas, size| {
        base(canvas, size, false);
        glow(canvas, size, 0.60);
    })
}

/// Передний план адаптивного значка: прозрачный фон, глиф в безопасной зоне.
pub fn app_icon_foreground(size_px: u32) -> (u32, u32, Vec<u8>) {
    render(size_px, |canvas, size| {
        glyph(canvas, size / 2.0, size / 2.0, size * 0.62, false);
    })
}

/// Монохромный слой (Android 13+): белый глиф на прозрачном.
pub fn app_icon_monochrome(size_px: u32) -> (u32, u32, Vec<u8>) {
    render(size_px, |canvas, size| {
        glyph(canvas, size / 2.0, size / 2.0, size * 0.62, true);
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

/// Фон: вертикальный градиент от `#2A2B2F` к `#0B0B0D` — как тело эталонных значков.
fn base(canvas: &skia_safe::Canvas, size: f32, masked: bool) {
    let mut paint = Paint::default();
    paint.set_anti_alias(true);
    paint.set_shader(vertical(
        &[
            Color4f::from(argb(1.0, [0x2A, 0x2B, 0x2F])),
            Color4f::from(argb(1.0, [0x17, 0x18, 0x1B])),
            Color4f::from(argb(1.0, [0x0B, 0x0B, 0x0D])),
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

/// Тёплое свечение за глифом: значки эталона подсвечены цветом глифа изнутри.
fn glow(canvas: &skia_safe::Canvas, size: f32, strength: f32) {
    let center = Point::new(size * 0.5, size * 0.44);
    let mut paint = Paint::default();
    paint.set_anti_alias(true);
    let colors = [
        Color4f::from(argb(0.30 * strength, ACCENT)),
        Color4f::from(argb(0.0, ACCENT)),
    ];
    paint.set_shader(skia_safe::gradient::shaders::radial_gradient(
        (center, size * 0.62),
        &skia_safe::gradient::Gradient::new(
            skia_safe::gradient::Colors::new(&colors, Some(&[0.0, 1.0]), TileMode::Clamp, None),
            skia_safe::gradient::Interpolation::default(),
        ),
        None,
    ));
    canvas.save();
    canvas.clip_path(&squircle(size, 0.0), skia_safe::ClipOp::Intersect, true);
    canvas.draw_rect(Rect::from_wh(size, size), &paint);
    canvas.restore();
}

/// Кромка значка: стеклянная рамка по контуру. По эталонным значкам (`home-dark-1.jpg`)
/// светлая линия вписана на ~1.2% внутрь, ярче сверху и гаснет к низу; у самого края
/// лежит мягкая внутренняя тень. Резких обводок нет: на 48 px они читаются «наклейкой».
fn edges(canvas: &skia_safe::Canvas, size: f32) {
    let rim = (size / 200.0).max(1.0);

    // Внутренняя тень: тело темнеет к краю, значок «вставлен» в стекло.
    let mut shade = Paint::default();
    shade.set_style(PaintStyle::Stroke);
    shade.set_anti_alias(true);
    shade.set_stroke_width(size * 0.075);
    shade.set_color(argb(0.55, [0, 0, 0]));
    shade.set_mask_filter(skia_safe::MaskFilter::blur(
        skia_safe::BlurStyle::Normal,
        size * 0.020,
        None,
    ));
    canvas.save();
    canvas.clip_path(&squircle(size, 0.0), skia_safe::ClipOp::Intersect, true);
    canvas.draw_path(&squircle(size, -size * 0.020), &shade);
    canvas.restore();

    // Стеклянная рамка: светлая линия, вписанная внутрь, с размытием.
    let inset = size * 0.012;
    let mut glass = Paint::default();
    glass.set_style(PaintStyle::Stroke);
    glass.set_stroke_width(rim * 1.7);
    glass.set_anti_alias(true);
    glass.set_shader(vertical(
        &[
            Color4f::from(white(0.26)),
            Color4f::from(white(0.08)),
            Color4f::from(white(0.16)),
        ],
        0.0,
        size,
    ));
    glass.set_mask_filter(skia_safe::MaskFilter::blur(
        skia_safe::BlurStyle::Normal,
        rim * 1.1,
        None,
    ));
    canvas.save();
    canvas.clip_path(&squircle(size, 0.0), skia_safe::ClipOp::Intersect, true);
    canvas.draw_path(&squircle(size, inset), &glass);
    canvas.restore();

    // Тонкая тёмная граница: отделяет значок от любого фона.
    let mut contour = Paint::default();
    contour.set_style(PaintStyle::Stroke);
    contour.set_stroke_width(rim);
    contour.set_anti_alias(true);
    contour.set_color(argb(0.40, [0, 0, 0]));
    contour.set_mask_filter(skia_safe::MaskFilter::blur(
        skia_safe::BlurStyle::Normal,
        rim * 0.5,
        None,
    ));
    canvas.draw_path(&squircle(size, rim / 2.0), &contour);
}

/// Глиф значка: ящик с «нейро»-искрой. Погрузчик в профиль на 48 px сливался в
/// кашу (колёса и кабина не читались), ящики на поддоне читались «складом», рулон —
/// «червяком». Ящик с искрой держит смысл «груз + нейро» двумя крупными формами.
fn glyph(canvas: &skia_safe::Canvas, cx: f32, cy: f32, s: f32, mono: bool) {
    let mut paint = Paint::default();
    paint.set_anti_alias(true);
    if mono {
        paint.set_color(white(1.0));
    }

    // Свечение: у эталонных значков глиф подсвечен своим цветом изнутри.
    if !mono {
        let mut halo = paint.clone();
        halo.set_color(argb(0.45, ACCENT));
        halo.set_mask_filter(skia_safe::MaskFilter::blur(
            skia_safe::BlurStyle::Normal,
            s * 0.055,
            None,
        ));
        shapes(canvas, cx, cy, s, &halo, mono);
    }
    shapes(canvas, cx, cy, s, &paint, mono);
}

/// Геометрия глифа: одна и та же для свечения и для самого рисунка.
fn shapes(canvas: &skia_safe::Canvas, cx: f32, cy: f32, s: f32, paint: &Paint, mono: bool) {
    let mut body = paint.clone();
    let mut spark = paint.clone();
    if !mono {
        body.set_shader(vertical(
            &[
                Color4f::from(argb(1.0, ACCENT)),
                Color4f::from(argb(1.0, ACCENT_LO)),
            ],
            cy - s * 0.14,
            cy + s * 0.34,
        ));
        spark.set_shader(vertical(
            &[
                Color4f::from(argb(1.0, [0xFF, 0xEC, 0xB8])),
                Color4f::from(argb(1.0, ACCENT_HI)),
            ],
            cy - s * 0.42,
            cy - s * 0.02,
        ));
    }

    // Ящик: чуть шире, чем выше, — так он читается коробкой, а не плиткой.
    let box_ = Rect::from_ltrb(
        cx - s * 0.38,
        cy - s * 0.16,
        cx + s * 0.16,
        cy + s * 0.34,
    );
    let radius = s * 0.055;
    let shape = RRect::new_rect_xy(box_, radius, radius);
    canvas.draw_rrect(shape, &body);

    // Крышка светлее тела, шов — сквозная щель: силуэт цел и в монохроме.
    if !mono {
        let mut lid = Paint::default();
        lid.set_anti_alias(true);
        lid.set_color(white(0.10));
        canvas.save();
        canvas.clip_rrect(shape, skia_safe::ClipOp::Intersect, true);
        canvas.draw_rect(
            Rect::from_ltrb(
                box_.left(),
                box_.top(),
                box_.right(),
                box_.top() + box_.height() * 0.26,
            ),
            &lid,
        );
        canvas.restore();
    }
    let seam = Rect::from_ltrb(
        box_.left() + s * 0.02,
        box_.top() + box_.height() * 0.26,
        box_.right() - s * 0.02,
        box_.top() + box_.height() * 0.26 + s * 0.022,
    );
    let mut cut = Paint::default();
    cut.set_anti_alias(true);
    cut.set_blend_mode(skia_safe::BlendMode::Clear);
    canvas.draw_rect(seam, &cut);

    // Искра «нейро» в правом верхнем углу: четыре луча с вогнутыми боками.
    canvas.draw_path(&spark_path(cx + s * 0.34, cy - s * 0.30, s * 0.19), &spark);
}

/// Четырёхлучевая искра: внешний радиус `r`, лучи с вогнутыми боками.
fn spark_path(cx: f32, cy: f32, r: f32) -> skia_safe::Path {
    let inner = r * 0.20;
    let mut b = skia_safe::PathBuilder::new();
    let dirs = [
        (0.0f32, -1.0f32),
        (1.0, 0.0),
        (0.0, 1.0),
        (-1.0, 0.0),
    ];
    for (i, (dx, dy)) in dirs.iter().enumerate() {
        let tip = Point::new(cx + dx * r, cy + dy * r);
        let (nx, ny) = dirs[(i + 1) % 4];
        let next = Point::new(cx + nx * r, cy + ny * r);
        let ctrl = Point::new(
            cx + (dx + nx) * inner,
            cy + (dy + ny) * inner,
        );
        if i == 0 {
            b.move_to(tip);
        } else {
            b.quad_to(ctrl, tip);
        }
        let _ = next;
    }
    b.quad_to(
        Point::new(cx + (dirs[0].0 - 1.0) * inner, cy + (dirs[0].1) * inner),
        Point::new(cx, cy - r),
    );
    b.close();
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
        assert_eq!(
            alpha(&at(&raster, 96, 8)),
            255,
            "верх по центру — тело сквиркла"
        );
    }

    #[test]
    fn глиф_жёлтый_и_в_центре() {
        let raster = app_icon(256);
        // Тело ящика ниже шва крышки — акцентный жёлтый.
        let px = at(&raster, 100, 150);
        assert!(px[0] > 200 && px[1] > 120 && px[2] < 140, "цвет {px:?}");
        // Фон в четверти значка — тёмный.
        let bg = at(&raster, 40, 40);
        assert!(bg[0] < 70 && bg[1] < 70 && bg[2] < 70, "фон {bg:?}");
        // Искра в правом верхнем углу светлее тела ящика.
        let spark = at(&raster, 190, 90);
        assert!(spark[0] > 240 && spark[1] > 210, "искра {spark:?}");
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
    fn монохромный_слой_белый_со_швом_крышки() {
        let raster = app_icon_monochrome(216);
        assert_eq!(
            at(&raster, 70, 140),
            [255, 255, 255, 255],
            "тело монохрома белое"
        );
        assert_eq!(alpha(&at(&raster, 4, 4)), 0, "фон прозрачный");
        let seam = at(&raster, 70, 105);
        assert!(seam[3] < 40, "шов крышки прозрачный: {seam:?}");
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
