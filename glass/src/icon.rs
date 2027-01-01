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
    surfaces, Color, Color4f, ColorType, ImageInfo, Paint, PaintStyle, PathBuilder, Point,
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
        glyph(canvas, size / 2.0, size / 2.0, size * 0.68, false);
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
        glyph(canvas, size / 2.0, size / 2.0, size * 0.56, false);
    })
}

/// Монохромный слой (Android 13+): белый глиф на прозрачном.
pub fn app_icon_monochrome(size_px: u32) -> (u32, u32, Vec<u8>) {
    render(size_px, |canvas, size| {
        glyph(canvas, size / 2.0, size / 2.0, size * 0.56, true);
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

/// Кромка: внутренняя тень, тёмный контур и верхний блик — рецепт §23.8 для плиток.
fn edges(canvas: &skia_safe::Canvas, size: f32) {
    let mut shade = Paint::default();
    shade.set_style(PaintStyle::Stroke);
    shade.set_anti_alias(true);
    shade.set_stroke_width(size * 0.09);
    shade.set_color(argb(0.55, [0, 0, 0]));
    shade.set_mask_filter(skia_safe::MaskFilter::blur(
        skia_safe::BlurStyle::Normal,
        size * 0.022,
        None,
    ));
    canvas.save();
    canvas.clip_path(&squircle(size, 0.0), skia_safe::ClipOp::Intersect, true);
    canvas.draw_path(&squircle(size, -size * 0.022), &shade);
    canvas.restore();

    let rim = (size / 200.0).max(1.0);
    let mut contour = Paint::default();
    contour.set_style(PaintStyle::Stroke);
    contour.set_stroke_width(rim);
    contour.set_anti_alias(true);
    contour.set_color(argb(0.45, [0, 0, 0]));
    canvas.draw_path(&squircle(size, rim / 2.0), &contour);

    let mut spec = Paint::default();
    spec.set_style(PaintStyle::Stroke);
    spec.set_stroke_width(rim * 1.6);
    spec.set_anti_alias(true);
    spec.set_shader(vertical(
        &[
            Color4f::from(white(0.32)),
            Color4f::from(white(0.10)),
            Color4f::from(white(0.0)),
        ],
        0.0,
        size * 0.16,
    ));
    canvas.save();
    canvas.clip_rect(
        Rect::from_wh(size, size * 0.18),
        skia_safe::ClipOp::Intersect,
        true,
    );
    canvas.draw_path(&squircle(size, rim / 2.0), &spec);
    canvas.restore();
}

/// Глиф: рулон ткани в профиль — цилиндр с видимым торцом и отверстием гильзы.
/// Читается и в 48 px: силуэт «рулон», а не абстрактное кольцо.
fn glyph(canvas: &skia_safe::Canvas, cx: f32, cy: f32, box_px: f32, mono: bool) {
    let s = box_px;
    let h = s * 0.48;
    let w = s * 0.66;
    let x0 = cx - w * 0.5;
    let y0 = cy - h * 0.5;
    let radius = h * 0.5;

    let body = {
        let mut b = PathBuilder::new();
        b.add_rrect(
            RRect::new_rect_xy(Rect::from_xywh(x0, y0, w, h), radius, radius),
            skia_safe::PathDirection::CW,
            None,
        );
        b.detach()
    };
    let mut paint = Paint::default();
    paint.set_anti_alias(true);
    if mono {
        paint.set_color(white(1.0));
    } else {
        paint.set_shader(vertical(
            &[
                Color4f::from(argb(1.0, ACCENT_HI)),
                Color4f::from(argb(1.0, ACCENT)),
                Color4f::from(argb(1.0, ACCENT_LO)),
            ],
            y0,
            y0 + h,
        ));
    }
    canvas.draw_path(&body, &paint);

    if mono {
        // Монохромный слой: гильза вырезается в прозрачность.
        let mut hole = PathBuilder::new();
        hole.add_circle(Point::new(x0 + s * 0.12, cy), s * 0.095, skia_safe::PathDirection::CW);
        let mut clear = Paint::default();
        clear.set_anti_alias(true);
        clear.set_blend_mode(skia_safe::BlendMode::Clear);
        canvas.draw_path(&hole.detach(), &clear);
        return;
    }

    // Торед: эллипс торца темнее тела, внутри — отверстие гильзы.
    canvas.save();
    canvas.clip_path(&body, skia_safe::ClipOp::Intersect, true);
    let face_c = Point::new(x0 + s * 0.12, cy);
    let face = Rect::from_xywh(
        face_c.x - s * 0.10,
        y0 + h * 0.06,
        s * 0.30,
        h * 0.88,
    );
    let mut face_paint = Paint::default();
    face_paint.set_anti_alias(true);
    face_paint.set_shader(vertical(
        &[
            Color4f::from(argb(1.0, ACCENT)),
            Color4f::from(argb(1.0, [0xC9, 0x77, 0x11])),
        ],
        face.top(),
        face.bottom(),
    ));
    canvas.draw_oval(face, &face_paint);

    let mut hole = PathBuilder::new();
    hole.add_circle(face_c, s * 0.095, skia_safe::PathDirection::CW);
    let mut hole_paint = Paint::default();
    hole_paint.set_anti_alias(true);
    hole_paint.set_color(argb(0.92, [0x2A, 0x1A, 0x04]));
    canvas.draw_path(&hole.detach(), &hole_paint);

    // Свет сверху: полоса по верхней трети тела.
    let mut spec = Paint::default();
    spec.set_style(PaintStyle::Stroke);
    spec.set_anti_alias(true);
    spec.set_stroke_width(h * 0.20);
    spec.set_color(white(0.22));
    spec.set_mask_filter(skia_safe::MaskFilter::blur(
        skia_safe::BlurStyle::Normal,
        h * 0.10,
        None,
    ));
    canvas.draw_line(
        Point::new(x0 + radius * 0.7, y0 + h * 0.22),
        Point::new(x0 + w - radius * 0.7, y0 + h * 0.22),
        &spec,
    );

    // Тень снизу: тело перестаёт быть плоской заливкой.
    let mut shade = Paint::default();
    shade.set_style(PaintStyle::Stroke);
    shade.set_anti_alias(true);
    shade.set_stroke_width(h * 0.22);
    shade.set_color(argb(0.30, [0x8A, 0x4C, 0x06]));
    shade.set_mask_filter(skia_safe::MaskFilter::blur(
        skia_safe::BlurStyle::Normal,
        h * 0.10,
        None,
    ));
    canvas.draw_line(
        Point::new(x0 + radius * 0.7, y0 + h * 0.94),
        Point::new(x0 + w - radius * 0.7, y0 + h * 0.94),
        &shade,
    );
    canvas.restore();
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
        // Правая половина рулона — чистое тело без торца и отверстия.
        let px = at(&raster, 176, 128);
        assert!(px[0] > 200 && px[1] > 120 && px[2] < 140, "цвет {px:?}");
        // Фон в четверти плитки — тёмный.
        let bg = at(&raster, 40, 40);
        assert!(bg[0] < 70 && bg[1] < 70 && bg[2] < 70, "фон {bg:?}");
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
    fn монохромный_слой_белый_с_вырезанной_гильзой() {
        let raster = app_icon_monochrome(216);
        let body = at(&raster, 130, 108);
        assert_eq!(body, [255, 255, 255, 255], "тело монохрома белое");
        assert_eq!(alpha(&at(&raster, 4, 4)), 0, "фон прозрачный");
        let hole = at(&raster, 78, 108);
        assert!(hole[3] < 40, "гильза вырезана, а не залита: {hole:?}");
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
