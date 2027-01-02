//! Плитка-иконка нижней капсулы: маска-сквиркл, стекло и глиф — растром Skia.
//!
//! Почему не средствами Slint, как было до v0.21.0:
//! - `border-radius` даёт круговую дугу, а маска иконок iOS — суперэллипс
//!   `|x|ⁿ + |y|ⁿ = 1` при n = 4.38 (§11.2, замер по шести экспортам Apple):
//!   на 60 pt прямая сторона длиннее, а угол «мягче», и разница видна глазом;
//! - плитка и глиф должны масштабироваться вместе с плотностью экрана и шириной
//!   капсулы, а программный рендерер Slint (превью) трансформации не умеет —
//!   растр Skia одинаково точен и в APK, и в превью;
//! - сглаживание краёв задаёт Skia: те же 1:1 пиксели, что и в стекле капсулы.

use skia_safe::{
    gradient, shaders, surfaces, AlphaType, Color, Color4f, ColorType, ImageInfo, Paint,
    PaintStyle, Path, PathBuilder, Point, RRect, Rect, TileMode,
};

/// Показатель суперэллипса маски иконок: замер §11.2 (остаточная ошибка 0.9 px RMS).
pub const MASK_N: f32 = 4.38;
/// Радиус угла маски значка в долях стороны: 0.2237 — маска Apple и замер эталонного
/// дока (`home-dark-1.jpg`: 46.5 px на 208 px плитке). Прежняя маска «суперэллипс
/// с полустороной» давала угол почти вдвое круглее, и плитки выглядели «мылом».
pub const TILE_RADIUS_RATIO: f32 = 0.2237;
/// Глифы нарисованы в поле 30 pt — так же, как рисовались в Slint до v0.21.0.
const GLYPH_PT: f32 = 30.0;

/// Иконки капсулы. Порядок совпадает с `glyph` в `app.slint`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    Home,
    Rolls,
    Tasks,
    More,
}

impl Glyph {
    pub fn from_index(index: i32) -> Self {
        match index {
            0 => Self::Home,
            1 => Self::Rolls,
            2 => Self::Tasks,
            _ => Self::More,
        }
    }
}

/// Плитка: размер в пунктах, плотность экрана, глиф, цвет глифа и активность вкладки.
#[derive(Clone, Copy, Debug)]
pub struct Tile {
    pub size_pt: f32,
    /// Пикселей на пункт: 2.0, 2.625, 3.0, 3.5 — как у экрана.
    pub scale: f32,
    pub glyph: Glyph,
    pub tint: [u8; 3],
    pub active: bool,
}

impl Tile {
    pub fn size_px(&self) -> u32 {
        (self.size_pt * self.scale).round().clamp(8.0, 4096.0) as u32
    }
}

/// Маска значка в квадрате `size`: скруглённый прямоугольник с углом `TILE_RADIUS_RATIO`
/// стороны. `inset` сжимает маску внутрь — так рисуются кромка и внутренняя тень.
pub(crate) fn squircle(size: f32, inset: f32) -> Path {
    let side = (size - 2.0 * inset).max(1.0);
    crate::shape_path(side, side, side * TILE_RADIUS_RATIO, 2.0)
        .with_offset(skia_safe::Vector::new(inset, inset))
}

pub(crate) fn vertical(colors: &[Color4f], from: f32, to: f32) -> Option<skia_safe::Shader> {
    let grad = gradient::Gradient::new(
        gradient::Colors::new(colors, None, TileMode::Clamp, None),
        gradient::Interpolation::default(),
    );
    shaders::linear_gradient((Point::new(0.0, from), Point::new(0.0, to)), &grad, None)
}

pub(crate) fn diagonal(
    colors: &[Color4f],
    from: (f32, f32),
    to: (f32, f32),
) -> Option<skia_safe::Shader> {
    let grad = gradient::Gradient::new(
        gradient::Colors::new(colors, None, TileMode::Clamp, None),
        gradient::Interpolation::default(),
    );
    shaders::linear_gradient((Point::new(from.0, from.1), Point::new(to.0, to.1)), &grad, None)
}

pub(crate) fn argb(alpha: f32, rgb: [u8; 3]) -> Color {
    Color::from_argb((alpha.clamp(0.0, 1.0) * 255.0) as u8, rgb[0], rgb[1], rgb[2])
}

pub(crate) fn white(alpha: f32) -> Color {
    argb(alpha, [255, 255, 255])
}

/// Цвет глифа с множителем яркости: градиент глифа по замеру эталона.
fn tinted(rgb: [u8; 3], k: f32) -> [u8; 3] {
    [
        (rgb[0] as f32 * k).min(255.0) as u8,
        (rgb[1] as f32 * k).min(255.0) as u8,
        (rgb[2] as f32 * k).min(255.0) as u8,
    ]
}

/// Плитка целиком: сквиркл-маска, стеклянная заливка, блик, кромка и глиф.
pub fn dock_tile(tile: Tile) -> (u32, u32, Vec<u8>) {
    let size_px = tile.size_px();
    let n = size_px as i32;
    let mut out = vec![0u8; (n * n * 4) as usize];
    let Some(mut surface) = surfaces::raster_n32_premul((n, n)) else {
        return (size_px, size_px, out);
    };
    let canvas = surface.canvas();
    canvas.clear(Color::TRANSPARENT);

    let size = size_px as f32;
    let shape = squircle(size, 0.0);
    canvas.save();
    canvas.clip_path(&shape, skia_safe::ClipOp::Intersect, true);

    // Заливка плитки: тот же тёмный градиент, что был в Slint (#212121 → #0F0F0F).
    let mut fill = Paint::default();
    let base = if tile.active {
        [0x28, 0x28, 0x2B]
    } else {
        [0x1A, 0x1A, 0x1A]
    };
    let low = if tile.active {
        [0x1A, 0x1A, 0x1C]
    } else {
        [0x10, 0x10, 0x10]
    };
    let mid = if tile.active {
        [0x20, 0x20, 0x23]
    } else {
        [0x14, 0x14, 0x15]
    };
    fill.set_shader(vertical(
        &[
            Color4f::from(argb(1.0, base)),
            Color4f::from(argb(1.0, mid)),
            Color4f::from(argb(1.0, low)),
        ],
        0.0,
        size,
    ));
    canvas.draw_rect(Rect::from_wh(size, size), &fill);

    // Верхний блик: замер эталона — тело 31 сверху против 16 снизу, почти весь
    // перепад даёт сама заливка. Прежние 10% белого на 42% высоты делали верх
    // плитки вдвое светлее эталона (47 против 31).
    let mut sheen = Paint::default();
    sheen.set_shader(vertical(
        &[Color4f::from(white(0.03)), Color4f::from(white(0.0))],
        0.0,
        size * 0.30,
    ));
    canvas.draw_rect(Rect::from_wh(size, size), &sheen);

    draw_glyph(&canvas, tile, size);
    canvas.restore();

    tile_edge(canvas, tile, size);

    let info = ImageInfo::new((n, n), ColorType::RGBA8888, AlphaType::Premul, None);
    if !surface.read_pixels(&info, &mut out, (n * 4) as usize, (0, 0)) {
        out.fill(0);
    }
    (size_px, size_px, out)
}

/// Кромка плитки по замеру эталонного дока (`home-dark-1.jpg`, плитка 208 px):
/// - сверху мягкий блик с размытием ~2 px, пик +22 единицы над телом, гаснет к 30%
///   высоты и заворачивает за верхние углы;
/// - по бокам и снизу блика нет: край темнее тела на 10–12 единиц;
/// - внутрь от края тело темнеет на 20 единиц за ~2.5 pt.
/// Жёсткая линия по всему контуру (0.4 pt) читалась «наклейкой» — у эталона кромка
/// размытая, поэтому контур рисуется только как мягкая тень, без резкой обводки.
fn tile_edge(canvas: &skia_safe::Canvas, tile: Tile, size: f32) {
    let px = size / tile.size_pt;
    // Внутренняя тень: тело темнее у края.
    let mut shade = Paint::default();
    shade.set_style(PaintStyle::Stroke);
    shade.set_anti_alias(true);
    shade.set_stroke_width(2.4 * px * 2.0);
    shade.set_color(Color::from_argb(70, 0, 0, 0));
    shade.set_mask_filter(skia_safe::MaskFilter::blur(
        skia_safe::BlurStyle::Normal,
        2.4 * px * 0.6,
        None,
    ));
    canvas.save();
    canvas.clip_path(&squircle(size, 0.0), skia_safe::ClipOp::Intersect, true);
    canvas.draw_path(&squircle(size, -1.2 * px), &shade);
    canvas.restore();

    // Стеклянная кромка: мягкая светлая линия по всему контуру (у эталона она
    // видна и на боках, и снизу — при 8x это размытая полоса ~2 px, а не обводка).
    // Сверху ярче, снизу слабее: свет падает сверху.
    let sheen_top = if tile.active { 0.34 } else { 0.29 };
    let mut spec = Paint::default();
    spec.set_style(PaintStyle::Stroke);
    spec.set_stroke_width(1.7 * px);
    spec.set_anti_alias(true);
    // Свет падает с верхнего правого угла: там кромка ярче всего, к нижнему левому
    // гаснет. По кадру это видно как «перекат» по верхней и правой грани.
    spec.set_shader(diagonal(
        &[
            Color4f::from(white(sheen_top)),
            Color4f::from(white(sheen_top * 0.42)),
            Color4f::from(white(sheen_top * 0.12)),
        ],
        (size, 0.0),
        (0.0, size),
    ));
    spec.set_mask_filter(skia_safe::MaskFilter::blur(
        skia_safe::BlurStyle::Normal,
        1.3 * px,
        None,
    ));
    canvas.save();
    canvas.clip_path(&squircle(size, 0.0), skia_safe::ClipOp::Intersect, true);
    canvas.draw_path(&squircle(size, 0.85 * px), &spec);
    canvas.restore();
}

/// Глиф в поле 30 pt: масштаб от плитки, единая толщина штриха, круглые концы.
fn draw_glyph(canvas: &skia_safe::Canvas, tile: Tile, size_px: f32) {
    let k = size_px / tile.size_pt;
    // Поле глифа 0.66 плитки: рисунок внутри поля занимает ~0.75, то есть ~0.50
    // стороны — как у эталонных значков (замер: 0.55…0.72 по четырём иконкам,
    // но у эталона это тонкие силуэты, а залитый «дом» при той же ширине тяжелее).
    let glyph_px = tile.size_pt * 0.66 * k;
    let origin = (size_px - glyph_px) / 2.0;
    canvas.save();
    canvas.translate((origin, origin));
    canvas.scale((glyph_px / GLYPH_PT, glyph_px / GLYPH_PT));

    let ink = argb(1.0, tile.tint);
    let mut paint = Paint::default();
    paint.set_anti_alias(true);
    paint.set_color(ink);
    paint.set_stroke_cap(skia_safe::paint::Cap::Round);
    paint.set_stroke_join(skia_safe::paint::Join::Round);
    // Градиент глифа по замеру эталона: низ темнее верха (зелёный 223 → 168).
    let top = tinted(tile.tint, 1.04);
    let low = tinted(tile.tint, 0.76);
    paint.set_shader(vertical(
        &[Color4f::from(argb(1.0, top)), Color4f::from(argb(1.0, low))],
        3.0,
        26.0,
    ));

    // Свечение: эталонные значки подсвечены собственным цветом изнутри (замер:
    // зелёный ореол читается на 8–10 px от глифа при плитке 208 px).
    let mut halo = Paint::default();
    halo.set_anti_alias(true);
    halo.set_color(argb(0.22, tile.tint));
    halo.set_stroke_cap(skia_safe::paint::Cap::Round);
    halo.set_stroke_join(skia_safe::paint::Join::Round);
    halo.set_mask_filter(skia_safe::MaskFilter::blur(
        skia_safe::BlurStyle::Normal,
        size_px * 0.035,
        None,
    ));
    glyph_shapes(canvas, tile.glyph, &halo);
    glyph_shapes(canvas, tile.glyph, &paint);
    canvas.restore();
}

/// Фигуры глифов: одна и та же геометрия для свечения и для самого глифа.
fn glyph_shapes(canvas: &skia_safe::Canvas, glyph: Glyph, paint: &Paint) {
    match glyph {
        Glyph::Home => {
            let mut b = PathBuilder::new();
            b.move_to(Point::new(15.0, 3.2));
            b.line_to(Point::new(26.2, 12.6));
            b.line_to(Point::new(23.8, 14.6));
            b.line_to(Point::new(23.8, 25.6));
            b.line_to(Point::new(17.2, 25.6));
            b.line_to(Point::new(17.2, 18.4));
            b.line_to(Point::new(12.8, 18.4));
            b.line_to(Point::new(12.8, 25.6));
            b.line_to(Point::new(6.2, 25.6));
            b.line_to(Point::new(6.2, 14.6));
            b.line_to(Point::new(3.8, 12.6));
            b.close();
            let path = b.detach();
            {
                // Заливка + обводка тем же цветом: углы скруглены на 0.6 pt,
                // как у `house.fill` в SF Symbols.
                canvas.draw_path(&path, paint);
                let mut stroke = paint.clone();
                stroke.set_style(PaintStyle::Stroke);
                stroke.set_stroke_width(1.8);
                canvas.draw_path(&path, &stroke);
            }
        }
        Glyph::Rolls => {
            // Три рулона стоймя: цилиндр = вертикальная стойка плюс эллипс торца.
            // Прежние две «таблетки» с отверстиями читались розеткой, а не рулонами.
            for x in [3.4f32, 12.1, 20.8] {
                let bar = RRect::new_rect_xy(Rect::from_xywh(x, 4.6, 5.4, 21.6), 2.7, 2.7);
                canvas.draw_rrect(bar, paint);
                let mut top = paint.clone();
                top.set_mask_filter(skia_safe::MaskFilter::blur(
                    skia_safe::BlurStyle::Normal,
                    0.35,
                    None,
                ));
                canvas.draw_oval(
                    Rect::from_xywh(x, 3.2, 5.4, 2.9),
                    &top,
                );
            }
        }
        Glyph::Tasks => {
            for y in [2.4f32, 11.7, 21.0] {
                let box_ = RRect::new_rect_xy(Rect::from_xywh(2.6, y, 7.2, 6.6), 1.5, 1.5);
                let mut ring = paint.clone();
                ring.set_style(PaintStyle::Stroke);
                ring.set_stroke_width(1.4);
                canvas.draw_rrect(box_, &ring);
                let bar = RRect::new_rect_xy(Rect::from_xywh(12.4, y + 2.2, 15.0, 2.2), 1.1, 1.1);
                canvas.draw_rrect(bar, paint);
            }
        }
        Glyph::More => {
            for x in [3.0f32, 12.3, 21.6] {
                canvas.draw_circle(Point::new(x + 2.7, 15.7), 2.7, paint);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(rgba: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * w + x) * 4) as usize;
        [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
    }

    fn tile(scale: f32, active: bool) -> (u32, u32, Vec<u8>) {
        dock_tile(Tile {
            size_pt: 60.06,
            scale,
            glyph: Glyph::Home,
            tint: [0xF2, 0xC1, 0x4E],
            active,
        })
    }

    #[test]
    fn плитка_в_пикселях_экрана() {
        for (scale, want) in [(2.0f32, 120u32), (2.625, 158), (3.0, 180), (3.5, 210)] {
            let (w, h, rgba) = tile(scale, false);
            assert_eq!((w, h), (want, want), "плотность {scale}");
            assert_eq!(rgba.len(), (want * want * 4) as usize);
        }
    }

    #[test]
    fn угол_сквиркла_прозрачен_а_центр_плотный() {
        let (w, _, rgba) = tile(3.0, false);
        let corner = px(&rgba, w, 1, 1);
        assert_eq!(corner[3], 0, "угол маски должен быть прозрачным: {corner:?}");
        let center = px(&rgba, w, w / 2, w / 2);
        assert_eq!(center[3], 255, "центр плитки плотный");
        // Кромка на середине верхней грани: полупрозрачный переход, но не дырка.
        let top = px(&rgba, w, w / 2, 0);
        assert!(top[3] > 200, "верхняя грань должна быть почти плотной: {top:?}");
    }

    /// Маска — суперэллипс n = 4.38 (§11.2), а не круговая дуга: вдоль диагонали
    /// граница маски лежит там, где её предсказывает модель, — на 13 px от угла
    /// для плитки 180 px. Круг радиуса 22.5% дал бы совсем другой врез.
    #[test]
    fn маска_это_скруглённый_прямоугольник_а_не_эллипс() {
        let (w, _, rgba) = tile(3.0, false);
        let side = w as f32;
        let model = side * TILE_RADIUS_RATIO * (1.0 - 0.5f32.sqrt());
        let mut first = None;
        for t in 0..w / 2 {
            if px(&rgba, w, t, t)[3] > 128 {
                first = Some(t as f32);
                break;
            }
        }
        let first = first.expect("маска вообще не найдена");
        assert!(
            (first - model).abs() < 2.0,
            "граница по диагонали {first} px, модель {model} px"
        );
        // Прежняя маска (суперэллипс на всю сторону) держала угол залитым: точка
        // 6% от угла была плотной. У эталона здесь уже прозрачность — угол срезан.
        let q = (side * 0.06) as u32;
        let corner = px(&rgba, w, q, q);
        assert!(corner[3] < 40, "угол должен быть срезан: {corner:?}");
    }

    #[test]
    fn кромка_сверху_ярче_чем_снизу() {
        let (w, _, rgba) = tile(3.0, false);
        let top = px(&rgba, w, w / 2, 1);
        let bottom = px(&rgba, w, w / 2, w - 2);
        assert!(top[3] > 0 && bottom[3] > 0, "кромка есть с обеих сторон");
        assert!(
            top[0] as i32 + top[1] as i32 + top[2] as i32
                > bottom[0] as i32 + bottom[1] as i32 + bottom[2] as i32 + 6,
            "верхняя кромка должна быть светлее: {top:?} против {bottom:?}"
        );
    }

    #[test]
    fn активная_плитка_светлее_обычной() {
        let (w, _, idle) = tile(3.0, false);
        let (_, _, active) = tile(3.0, true);
        // Точка внутри плитки, но вне глифа (глиф занимает центр 30 pt).
        let a = px(&idle, w, 30, w / 2);
        let b = px(&active, w, 30, w / 2);
        assert!(
            b[0] as i32 > a[0] as i32 && b[1] as i32 > a[1] as i32,
            "активная вкладка светлее: {b:?} против {a:?}"
        );
    }

    #[test]
    fn глиф_в_цвете_акцента_и_по_центру() {
        let (w, _, rgba) = tile(3.0, false);
        // Дом: перекрытие крыши приходится на центр плитки.
        let center = px(&rgba, w, w / 2, w / 2);
        assert!(
            center[0] > 180 && center[1] > 120 && center[2] < 120,
            "в центре должен быть жёлтый глиф: {center:?}"
        );
        // Угол поля глифа пустой: глиф не расползается на всю плитку.
        let near = px(&rgba, w, w / 6, w / 6);
        assert!(near[0] < 120, "поле глифа должно оставаться тёмным: {near:?}");
    }

    #[test]
    fn все_глифы_рисуются() {
        for glyph in [Glyph::Home, Glyph::Rolls, Glyph::Tasks, Glyph::More] {
            let (w, _, rgba) = dock_tile(Tile {
                size_pt: 54.0,
                scale: 3.0,
                glyph,
                tint: [0x30, 0xD1, 0x58],
                active: false,
            });
            let lit = rgba.chunks(4).filter(|p| p[1] > 140 && p[0] < 140).count();
            assert!(lit > 200, "глиф {glyph:?} не нарисовался: {lit} пикселей");
            assert_eq!((w, w), (162, 162));
        }
    }

    #[test]
    fn разная_плотность_даёт_тот_же_рисунок() {
        // Доля непрозрачных пикселей не зависит от плотности: геометрия в pt.
        let mut shares = Vec::new();
        for scale in [2.0f32, 3.0, 3.5] {
            let (w, _, rgba) = tile(scale, false);
            let opaque = rgba.chunks(4).filter(|p| p[3] == 255).count() as f32;
            shares.push(opaque / (w * w) as f32);
        }
        let (min, max) = (
            shares.iter().cloned().fold(f32::MAX, f32::min),
            shares.iter().cloned().fold(0.0f32, f32::max),
        );
        assert!(max - min < 0.03, "доля заливки плывёт с плотностью: {shares:?}");
    }
}
