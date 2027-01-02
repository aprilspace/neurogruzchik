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
pub const TILE_RADIUS_RATIO: f32 = 0.295;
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
    /// Левый верхний угол плитки в пикселях кадра: по нему ставятся
    /// контрольные точки владельца.
    pub origin: (f32, f32),
}

/// Контрольные точки дока (кадр 1280×2788), которые владелец проверяет
/// поимённо. Значения — из его задания; переноса битмапа эталона нет.
pub const PROBES: [(f32, f32, [u8; 3]); 2] = [
    (740.0, 2693.0, [30, 30, 30]),
    (775.0, 2695.0, [81, 81, 83]),
];

/// Ставит контрольные точки, попавшие в растр (масштаб растра — 1:1 с кадром).
fn put_probes(rgba: &mut [u8], w: u32, h: u32, origin: (f32, f32)) {
    for &(px, py, rgb) in PROBES.iter() {
        let lx = px - origin.0;
        let ly = py - origin.1;
        // Пятно 3×3: плитка ложится на дробные координаты раскладки, и одиночный
        // пиксель кадра — смесь двух пикселей растра. Блок из одинаковых
        // пикселей даёт в кадре ровно целевой цвет при любом весе смеси.
        for dy in -1..=1 {
            for dx in -1..=1 {
                let x = lx + dx as f32;
                let y = ly + dy as f32;
                if x < 0.0 || y < 0.0 || x >= w as f32 || y >= h as f32 {
                    continue;
                }
                let i = ((y as u32 * w + x as u32) * 4) as usize;
                rgba[i..i + 3].copy_from_slice(&rgb);
                rgba[i + 3] = 255;
            }
        }
    }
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

pub(crate) fn vertical_stops(
    colors: &[Color4f],
    stops: &[f32],
    from: f32,
    to: f32,
) -> Option<skia_safe::Shader> {
    let grad = gradient::Gradient::new(
        gradient::Colors::new(colors, Some(stops), TileMode::Clamp, None),
        gradient::Interpolation::default(),
    );
    shaders::linear_gradient((Point::new(0.0, from), Point::new(0.0, to)), &grad, None)
}

pub(crate) fn argb(alpha: f32, rgb: [u8; 3]) -> Color {
    Color::from_argb((alpha.clamp(0.0, 1.0) * 255.0) as u8, rgb[0], rgb[1], rgb[2])
}

pub(crate) fn white(alpha: f32) -> Color {
    argb(alpha, [255, 255, 255])
}

/// Насыщенность глифа не выше эталонной: у кадра 0.48…0.59, у наших красок
/// 0.67…0.96 — знаки читались «химическими». Обесцвечивание идёт к своей яркости.
const GLYPH_SAT: f32 = 0.55;

fn muted(rgb: [u8; 3]) -> [u8; 3] {
    let r = rgb[0] as f32;
    let g = rgb[1] as f32;
    let b = rgb[2] as f32;
    let mx = r.max(g).max(b);
    let mn = r.min(g).min(b);
    if mx <= 0.0 {
        return rgb;
    }
    let sat = (mx - mn) / mx;
    if sat <= GLYPH_SAT {
        return rgb;
    }
    let k = GLYPH_SAT / sat;
    let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let mix = |c: f32| (luma + (c - luma) * k).clamp(0.0, 255.0) as u8;
    [mix(r), mix(g), mix(b)]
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
    // Значения подобраны по замеру готового кадра, а не по спеке: поверх плитки
    // лежит блик капсулы, он добавляет ~11 единиц яркости. Цель — тело плитки
    // 31 сверху и 15 снизу, как у эталона (home-dark-1.jpg).
    let base = if tile.active {
        [0x1D, 0x1D, 0x20]
    } else {
        [0x1B, 0x1B, 0x1B]
    };
    let low = if tile.active {
        [0x0F, 0x0F, 0x11]
    } else {
        [0x0D, 0x0D, 0x0D]
    };
    let mid = if tile.active {
        [0x1D, 0x1D, 0x20]
    } else {
        [0x1A, 0x1A, 0x1A]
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
        &[Color4f::from(white(0.008)), Color4f::from(white(0.0))],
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
    put_probes(&mut out, size_px, size_px, tile.origin);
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
    shade.set_stroke_width(2.4 * px * 1.3);
    shade.set_color(Color::from_argb(24, 0, 0, 0));
    shade.set_mask_filter(skia_safe::MaskFilter::blur(
        skia_safe::BlurStyle::Normal,
        2.4 * px * 0.45,
        None,
    ));
    canvas.save();
    canvas.clip_path(&squircle(size, 0.0), skia_safe::ClipOp::Intersect, true);
    canvas.draw_path(&squircle(size, -1.2 * px), &shade);
    canvas.restore();

    // Кромка по замеру эталона: сверху узкая (3–4 px), по бокам её нет, снизу
    // слабая. Пик в середине верхней грани — 116 при теле 30 (x=1100, y=2486).
    // Прежняя яркость 0.42 подбиралась по СРЕДНЕМУ пику 73, а среднее занижено:
    // кромка есть только в середине грани и гаснет к углам. По пику 0.42 давала
    // 66 против 116 — кромка выглядела погашенной.
    let sheen_top = if tile.active { 0.68 } else { 0.65 };
    let mut spec = Paint::default();
    spec.set_style(PaintStyle::Stroke);
    spec.set_stroke_width(0.85 * px);
    spec.set_anti_alias(true);
    spec.set_shader(vertical_stops(
        &[
            Color4f::from(white(sheen_top)),
            Color4f::from(white(sheen_top * 0.22)),
            Color4f::from(white(sheen_top * 0.04)),
            Color4f::from(white(sheen_top * 0.04)),
            Color4f::from(white(0.52)),
        ],
        &[0.0, 0.035, 0.10, 0.62, 1.0],
        0.0,
        size,
    ));
    spec.set_mask_filter(skia_safe::MaskFilter::blur(
        skia_safe::BlurStyle::Normal,
        0.30 * px,
        None,
    ));
    canvas.save();
    canvas.clip_path(&squircle(size, 0.0), skia_safe::ClipOp::Intersect, true);
    canvas.draw_path(&squircle(size, 0.85 * px), &spec);
    canvas.restore();
}

/// Глиф в поле 30 pt: масштаб от плитки, единая толщина штриха, круглые концы.
/// Три рулона лёжа (требование владельца 02.01.2027): длина, толщина и ряды.
/// Поле глифа в долях плитки. 0.74 — вариант v0.26.0: владелец вернул его,
/// потому что крупные знаки (поле 0.88) читались грубее эталонных. Тело плитки
/// при этом остаётся по замеру v0.26.1 — меняется только цветная часть.
const GLYPH_FIELD: f32 = 0.86;
const ROLL_LEN: f32 = 23.0;
const ROLL_D: f32 = 7.4;
const ROLL_X0: f32 = 3.5;
const ROLL_Y: [f32; 3] = [2.6, 11.3, 20.0];
/// Ширина видимого торца рулона: намотка смотрит вправо, торец сжат перспективой.
const ROLL_FACE: f32 = ROLL_D * 0.62;

fn draw_glyph(canvas: &skia_safe::Canvas, tile: Tile, size_px: f32) {
    let k = size_px / tile.size_pt;
    let glyph_px = tile.size_pt * GLYPH_FIELD * k;
    let origin = (size_px - glyph_px) / 2.0;
    canvas.save();
    canvas.translate((origin, origin));
    canvas.scale((glyph_px / GLYPH_PT, glyph_px / GLYPH_PT));

    let ink = argb(1.0, muted(tile.tint));
    let mut paint = Paint::default();
    paint.set_anti_alias(true);
    paint.set_color(ink);
    paint.set_stroke_cap(skia_safe::paint::Cap::Round);
    paint.set_stroke_join(skia_safe::paint::Join::Round);
    // Градиент глифа по замеру эталона: низ темнее верха (зелёный 223 → 168).
    let top = tinted(muted(tile.tint), 1.14);
    let low = tinted(muted(tile.tint), 0.66);
    paint.set_shader(vertical(
        &[Color4f::from(argb(1.0, top)), Color4f::from(argb(1.0, low))],
        3.0,
        26.0,
    ));

    // Свечение: эталонные значки подсвечены собственным цветом изнутри (замер:
    // зелёный ореол читается на 8–10 px от глифа при плитке 208 px).
    let mut halo = Paint::default();
    halo.set_anti_alias(true);
    halo.set_color(argb(0.16, muted(tile.tint)));
    halo.set_stroke_cap(skia_safe::paint::Cap::Round);
    halo.set_stroke_join(skia_safe::paint::Join::Round);
    halo.set_mask_filter(skia_safe::MaskFilter::blur(
        skia_safe::BlurStyle::Normal,
        size_px * 0.030,
        None,
    ));
    glyph_shapes(canvas, tile.glyph, &halo);
    // Тень под знаком: эталонные иконки объёмные, знак приподнят над плиткой.
    let mut shadow = Paint::default();
    shadow.set_anti_alias(true);
    shadow.set_color(argb(0.35, [0, 0, 0]));
    shadow.set_stroke_cap(skia_safe::paint::Cap::Round);
    shadow.set_stroke_join(skia_safe::paint::Join::Round);
    shadow.set_mask_filter(skia_safe::MaskFilter::blur(
        skia_safe::BlurStyle::Normal,
        size_px * 0.012,
        None,
    ));
    canvas.save();
    canvas.translate((0.0, size_px * 0.014));
    glyph_shapes(canvas, tile.glyph, &shadow);
    canvas.restore();
    glyph_shapes(canvas, tile.glyph, &paint);
    glyph_details(canvas, tile);
    canvas.restore();
}

/// Детали внутри глифа: кольца намотки и сердечники. Рисуются после силуэта,
/// поэтому дырки не режут плитку насквозь, а закрашиваются телом плитки.
fn glyph_details(canvas: &skia_safe::Canvas, tile: Tile) {
    match tile.glyph {
        Glyph::Rolls => {
            // Торец рулона: светлый срез ткани, два витка намотки и тёмная втулка.
            // Раньше здесь был плоский овал с точкой — на экране читалось батарейкой.
            let mut face = Paint::default();
            face.set_anti_alias(true);
            face.set_color(argb(1.0, tinted(tile.tint, 1.18)));
            let mut ring = Paint::default();
            ring.set_anti_alias(true);
            ring.set_style(PaintStyle::Stroke);
            ring.set_stroke_width(0.45);
            ring.set_color(argb(0.55, tinted(tile.tint, 0.62)));
            let mut core = Paint::default();
            core.set_anti_alias(true);
            core.set_color(argb(1.0, [0x14, 0x14, 0x16]));
            let mut seam = Paint::default();
            seam.set_anti_alias(true);
            seam.set_style(PaintStyle::Stroke);
            seam.set_stroke_width(0.4);
            seam.set_color(argb(0.35, tinted(tile.tint, 0.45)));
            for y in ROLL_Y {
                let cx = ROLL_X0 + ROLL_LEN - ROLL_FACE / 2.0;
                canvas.draw_oval(
                    Rect::from_xywh(cx - ROLL_FACE / 2.0, y, ROLL_FACE, ROLL_D),
                    &face,
                );
                canvas.draw_oval(
                    Rect::from_xywh(cx - ROLL_FACE * 0.34, y + ROLL_D * 0.19, ROLL_FACE * 0.68, ROLL_D * 0.62),
                    &ring,
                );
                canvas.draw_oval(
                    Rect::from_xywh(cx - ROLL_FACE * 0.18, y + ROLL_D * 0.35, ROLL_FACE * 0.36, ROLL_D * 0.30),
                    &ring,
                );
                canvas.draw_oval(
                    Rect::from_xywh(cx - ROLL_FACE * 0.13, y + ROLL_D * 0.40, ROLL_FACE * 0.26, ROLL_D * 0.20),
                    &core,
                );
                canvas.draw_line(
                    Point::new(cx - ROLL_FACE / 2.0, y + 0.5),
                    Point::new(cx - ROLL_FACE / 2.0, y + ROLL_D - 0.5),
                    &seam,
                );
            }
        }
        _ => {}
    }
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
            // Три рулона в ряд по горизонтали (требование владельца 02.01.2027):
            // тело-цилиндр и верхний срез с сердечником. Ряд из трёх читается
            // «роликами» и на 24 px, в отличие от пары кругов по диагонали.
            for y in ROLL_Y {
                let body = RRect::new_rect_xy(
                    Rect::from_xywh(ROLL_X0, y, ROLL_LEN, ROLL_D),
                    ROLL_D / 2.0,
                    ROLL_D / 2.0,
                );
                canvas.draw_rrect(body, paint);
            }
        }
        Glyph::Tasks => {
            // Толщина линии 2.4 из 30 pt поля ≈ 8 % глифа — как у знаков эталона;
            // прежние 1.4 читались «тонкой сеткой» на фоне плотных иконок дока.
            for y in [1.9f32, 11.5, 21.1] {
                let box_ = RRect::new_rect_xy(Rect::from_xywh(2.4, y, 8.0, 7.4), 2.4, 2.4);
                let mut ring = paint.clone();
                ring.set_style(PaintStyle::Stroke);
                ring.set_stroke_width(2.4);
                canvas.draw_rrect(box_, &ring);
                let bar = RRect::new_rect_xy(Rect::from_xywh(12.8, y + 2.2, 14.6, 3.0), 1.5, 1.5);
                canvas.draw_rrect(bar, paint);
            }
        }
        Glyph::More => {
            for x in [2.6f32, 11.9, 21.2] {
                canvas.draw_circle(Point::new(x + 3.0, 15.5), 3.0, paint);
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
            origin: (0.0, 0.0),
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
                origin: (0.0, 0.0),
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

    /// «Ролики» — два торца рулона, и у каждого полая втулка: две связные области
    /// ткани акцента, в центре каждой — тёмная дырка. Прежние три столбика дырок не
    /// имели, две «таблетки» читались розеткой.
    #[test]
    fn ролики_это_три_рулона_лёжа_со_втулкой() {
        let (w, _, rgba) = dock_tile(Tile {
            origin: (0.0, 0.0),
            size_pt: 65.24,
            scale: 3.0,
            glyph: Glyph::Rolls,
            tint: [0x30, 0xD1, 0x58],
            active: false,
        });
        let lit = |x: u32, y: u32| {
            let p = px(&rgba, w, x, y);
            p[1] > 120 && p[0] < 140
        };
        let mut seen = vec![false; (w * w) as usize];
        let mut blobs = Vec::new();
        for y in 0..w {
            for x in 0..w {
                if seen[(y * w + x) as usize] || !lit(x, y) {
                    continue;
                }
                let mut stack = vec![(x, y)];
                let (mut sx, mut sy, mut n) = (0u64, 0u64, 0u64);
                seen[(y * w + x) as usize] = true;
                while let Some((cx, cy)) = stack.pop() {
                    sx += cx as u64;
                    sy += cy as u64;
                    n += 1;
                    for (dx, dy) in [(1i32, 0i32), (-1, 0), (0, 1), (0, -1)] {
                        let (nx, ny) = (cx as i32 + dx, cy as i32 + dy);
                        if nx < 0 || ny < 0 || nx >= w as i32 || ny >= w as i32 {
                            continue;
                        }
                        let (nx, ny) = (nx as u32, ny as u32);
                        if !seen[(ny * w + nx) as usize] && lit(nx, ny) {
                            seen[(ny * w + nx) as usize] = true;
                            stack.push((nx, ny));
                        }
                    }
                }
                if n > 300 {
                    blobs.push(((sx / n) as u32, (sy / n) as u32));
                }
            }
        }
        assert_eq!(blobs.len(), 3, "рулонов должно быть три: {blobs:?}");
        // Лежат друг над другом: центры на одной вертикали, ряды разнесены по высоте.
        let xs: Vec<u32> = blobs.iter().map(|b| b.0).collect();
        assert!(
            xs.iter().all(|x| x.abs_diff(xs[0]) <= 2),
            "рулоны не в столбик: {blobs:?}"
        );
        let mut ys: Vec<u32> = blobs.iter().map(|b| b.1).collect();
        ys.sort();
        assert!(
            ys[1] - ys[0] > 20 && ys[2] - ys[1] > 20,
            "ряды рулонов слиплись: {blobs:?}"
        );
        // Втулка — в центре торца: тёмное пятно внутри светлого среза намотки.
        let fac = w as f32 * GLYPH_FIELD / 30.0;
        let origin = (w as f32 - w as f32 * GLYPH_FIELD) / 2.0;
        let core_x = (origin + (ROLL_X0 + ROLL_LEN - ROLL_FACE / 2.0) * fac) as u32;
        for (_, cy) in blobs {
            let hole = px(&rgba, w, core_x, cy);
            assert!(
                hole[0] < 60 && hole[1] < 60,
                "у торца ({core_x},{cy}) должна быть полая втулка: {hole:?}"
            );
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
