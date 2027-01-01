//! Стеклянный материал на Skia: размытие фона, тон, кромки.
//!
//! Возвращает пиксели RGBA (premultiplied) — их отдаём в Slint как `Image`.
//! Пока фон под стеклом — градиент приложения (docs/UI27_REQUIREMENTS.md, R2/S2):
//! содержимое под элементом начнём размывать, когда кадром будет владеть Skia.

use skia_safe::{
    gradient::{shaders as gradient_shaders, Colors, Gradient, Interpolation},
    canvas::SrcRectConstraint, image_filters, surfaces, AlphaType, ClipOp, Color, Color4f,
    ColorType, Image, ImageInfo, Paint, PaintStyle, Point, RRect, Rect, TileMode,
};

/// Размеры и материал стекла в физических пикселях.
#[derive(Clone, Copy, Debug)]
pub struct Glass {
    pub width: u32,
    pub height: u32,
    /// Радиус скругления; половина высоты даёт капсулу.
    pub radius: f32,
    /// Сигма размытия фона под стеклом, px.
    pub blur: f32,
    /// Тон стекла: белый поверх фона, 0..1.
    pub tone: f32,
}

impl Glass {
    pub fn capsule(width: u32, height: u32) -> Self {
        Self { width, height, radius: height as f32 / 2.0, blur: height as f32 * 0.18, tone: 0.055 }
    }
}

fn linear(p0: Point, p1: Point, colors: &[Color], pos: Option<&[f32]>) -> Option<skia_safe::Shader> {
    let colors: Vec<Color4f> = colors.iter().map(|c| Color4f::from(*c)).collect();
    let gradient = Gradient::new(Colors::new(&colors, pos, TileMode::Clamp, None), Interpolation::default());
    gradient_shaders::linear_gradient((p0, p1), &gradient, None)
}

fn backdrop(w: i32, h: i32) -> Option<Image> {
    let mut surface = surfaces::raster_n32_premul((w, h))?;
    let shader = linear(
        Point::new(0.0, 0.0),
        Point::new(0.0, h as f32),
        &[
            Color::from_argb(255, 26, 27, 43),  // #1A1B2B — фон приложения
            Color::from_argb(255, 18, 18, 28),  // #12121C
            Color::from_argb(255, 11, 11, 17),  // #0B0B11
        ],
        Some(&[0.0, 0.45, 1.0]),
    )?;
    let mut paint = Paint::default();
    paint.set_shader(shader);
    surface.canvas().draw_rect(Rect::from_wh(w as f32, h as f32), &paint);
    Some(surface.image_snapshot())
}

/// Рисует стекло и отдаёт RGBA premultiplied построчно сверху вниз.
pub fn render(glass: Glass) -> Vec<u8> {
    let (w, h) = (glass.width.max(1) as i32, glass.height.max(1) as i32);
    let mut out = vec![0u8; (w * h * 4) as usize];
    let Some(mut surface) = surfaces::raster_n32_premul((w, h)) else { return out };
    let canvas = surface.canvas();
    canvas.clear(Color::TRANSPARENT);

    let rect = Rect::from_wh(w as f32, h as f32);
    let rrect = RRect::new_rect_xy(rect, glass.radius, glass.radius);
    canvas.save();
    canvas.clip_rrect(rrect, ClipOp::Intersect, true);

    // Фон под стеклом: снимок градиента, размытый настоящим фильтром Skia.
    if let Some(bg) = backdrop(w, h) {
        let mut paint = Paint::default();
        paint.set_image_filter(image_filters::blur((glass.blur, glass.blur), None, None, None));
        canvas.draw_image_rect(
            &bg,
            Some((&Rect::from_wh(w as f32, h as f32), SrcRectConstraint::Fast)),
            rect,
            &paint,
        );
    }

    // Тон стекла: чуть светлее к верху, как у материала в ките.
    if let Some(shader) = linear(
        Point::new(0.0, 0.0),
        Point::new(0.0, h as f32),
        &[
            Color::from_argb((glass.tone * 0.55 * 255.0) as u8, 255, 255, 255),
            Color::from_argb((glass.tone * 0.85 * 255.0) as u8, 255, 255, 255),
        ],
        None,
    ) {
        let mut paint = Paint::default();
        paint.set_shader(shader);
        canvas.draw_rect(rect, &paint);
    }

    // Верхний блик: узкая светлая полоса по кромке — «стекло» без неё не читается.
    if let Some(shader) = linear(
        Point::new(0.0, 0.0),
        Point::new(0.0, h as f32 * 0.28),
        &[Color::from_argb(30, 255, 255, 255), Color::from_argb(0, 255, 255, 255)],
        None,
    ) {
        let mut paint = Paint::default();
        paint.set_shader(shader);
        canvas.draw_rect(rect, &paint);
    }

    // Кромка: тонкая светлая линия — без неё стекло не читается на тёмном фоне.
    let mut rim = Paint::default();
    rim.set_style(PaintStyle::Stroke);
    rim.set_stroke_width(1.0);
    rim.set_anti_alias(true);
    rim.set_color(Color::from_argb(46, 255, 255, 255));
    canvas.draw_rrect(rrect, &rim);

    canvas.restore();

    let info = ImageInfo::new((w, h), ColorType::RGBA8888, AlphaType::Premul, None);
    if !surface.read_pixels(&info, &mut out, (w * 4) as usize, (0, 0)) {
        out.fill(0);
    }
    out
}

/// Готовая плашка для нижней панели: 1125×204 = 375×68 pt при 3x.
pub fn nav_panel() -> (u32, u32, Vec<u8>) {
    let glass = Glass { width: 1125, height: 204, radius: 0.0, blur: 18.0, tone: 0.13 };
    (glass.width, glass.height, render(glass))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alpha_at(rgba: &[u8], w: u32, x: u32, y: u32) -> u8 {
        rgba[((y * w + x) * 4 + 3) as usize]
    }

    #[test]
    fn капсула_прозрачна_по_углам_и_плотна_в_центре() {
        let glass = Glass::capsule(200, 80);
        let rgba = render(glass);
        assert_eq!(rgba.len(), 200 * 80 * 4);
        assert_eq!(alpha_at(&rgba, 200, 0, 0), 0, "угол должен быть прозрачным");
        assert_eq!(alpha_at(&rgba, 200, 100, 40), 255, "центр капсулы плотный");
    }

    #[test]
    fn в_центре_светлее_чем_внизу() {
        let rgba = render(Glass { width: 200, height: 200, radius: 0.0, blur: 12.0, tone: 0.13 });
        let at = |x: u32, y: u32| rgba[((y * 200 + x) * 4) as usize] as i32;
        assert!(at(100, 4) > at(100, 195), "верхний блик светлее нижней кромки");
    }

    #[test]
    fn панель_навигации_имеет_нужный_размер() {
        let (w, h, rgba) = nav_panel();
        assert_eq!((w, h), (1125, 204));
        assert_eq!(rgba.len(), (w * h * 4) as usize);
    }
}
