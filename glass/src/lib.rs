//! Стеклянный материал капсулы нижней навигации — на Skia.
//!
//! Материал полупрозрачный: капсула лежит поверх экрана, поэтому под стеклом
//! должно быть видно содержимое. Сам растр даёт блюр фона, тон, кромки и блик;
//! пиксели отдаём в Slint как `Image` (RGBA, premultiplied).
//!
//! Эталон — док с эталонных скриншотов (`docs/IOS27_STYLE.md` §10.1, §19.1):
//! капсула 341×92 pt, кромка волосяная, интерьер = фон + 5…15 по яркости.

use skia_safe::{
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
    /// Тон стекла поверх фона, 0..1.
    pub tone: f32,
    /// Непрозрачность интерьера: 1 — глухое стекло, 0.5 — просвечивает.
    pub alpha: f32,
    /// Яркость кромки, 0..1.
    pub edge: f32,
}

impl Glass {
    /// Капсула в 3x: 341×92 pt эталонного дока.
    pub fn dock_capsule() -> Self {
        Self {
            width: 1023,
            height: 276,
            radius: 138.0,
            blur: 24.0,
            tone: 0.20,
            alpha: 0.58,
            edge: 0.20,
        }
    }
}

/// Фон под стеклом: градиент экрана приложения (§22 — содержимое под капсулой
/// пока не читается, но фон известен и совпадает с тем, что рисует Slint).
fn backdrop(w: i32, h: i32) -> Option<Image> {
    let mut surface = surfaces::raster_n32_premul((w, h))?;
    let canvas = surface.canvas();
    let stops = [
        Color::from_argb(255, 26, 27, 43), // #1A1B2B
        Color::from_argb(255, 18, 18, 28), // #12121C
        Color::from_argb(255, 11, 11, 17), // #0B0B11
    ];
    let mut paint = Paint::default();
    let colors: Vec<Color4f> = stops.iter().map(|c| Color4f::from(*c)).collect();
    let gradient = skia_safe::gradient::Gradient::new(
        skia_safe::gradient::Colors::new(
            &colors,
            Some(&[0.0, 0.45, 1.0]),
            TileMode::Clamp,
            None,
        ),
        skia_safe::gradient::Interpolation::default(),
    );
    paint.set_shader(skia_safe::gradient::shaders::linear_gradient(
        (Point::new(0.0, 0.0), Point::new(0.0, h as f32)),
        &gradient,
        None,
    ));
    canvas.draw_rect(Rect::from_wh(w as f32, h as f32), &paint);
    Some(surface.image_snapshot())
}

/// Рисует материал и отдаёт RGBA premultiplied построчно сверху вниз.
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

    // Размытый фон — с заданной непрозрачностью: сквозь стекло видно экран.
    if let Some(bg) = backdrop(w, h) {
        let mut paint = Paint::default();
        paint.set_alpha_f(glass.alpha.clamp(0.0, 1.0));
        paint.set_image_filter(image_filters::blur((glass.blur, glass.blur), None, None, None));
        canvas.draw_image_rect(
            &bg,
            Some((&rect, SrcRectConstraint::Fast)),
            rect,
            &paint,
        );
    }

    // Тон стекла: холодный, чуть светлее к верху (эталон §10.2: интерьер = фон + 5…15).
    let mut tone = Paint::default();
    let band = (h as f32 * 0.55).max(1.0);
    let colors = [
        Color4f::from(Color::from_argb((glass.tone * 0.55 * 255.0) as u8, 214, 224, 255)),
        Color4f::from(Color::from_argb((glass.tone * 0.85 * 255.0) as u8, 226, 233, 255)),
    ];
    let gradient = skia_safe::gradient::Gradient::new(
        skia_safe::gradient::Colors::new(&colors, None, TileMode::Clamp, None),
        skia_safe::gradient::Interpolation::default(),
    );
    tone.set_shader(skia_safe::gradient::shaders::linear_gradient(
        (Point::new(0.0, 0.0), Point::new(0.0, band)),
        &gradient,
        None,
    ));
    canvas.draw_rect(rect, &tone);

    // Блик по верхней кромке и свет снизу — по рецепту внутренних теней §19.1.
    let sheen_h = (h as f32 * 0.10).max(2.0);
    let mut sheen = Paint::default();
    let sheen_colors = [Color4f::from(Color::from_argb(72, 236, 241, 255)), Color4f::from(Color::TRANSPARENT)];
    let gradient = skia_safe::gradient::Gradient::new(
        skia_safe::gradient::Colors::new(&sheen_colors, None, TileMode::Clamp, None),
        skia_safe::gradient::Interpolation::default(),
    );
    sheen.set_shader(skia_safe::gradient::shaders::linear_gradient(
        (Point::new(0.0, 0.0), Point::new(0.0, sheen_h)),
        &gradient,
        None,
    ));
    canvas.draw_rect(rect, &sheen);

    let mut under = Paint::default();
    let under_colors = [Color4f::from(Color::TRANSPARENT), Color4f::from(Color::from_argb(34, 255, 255, 255))];
    let gradient = skia_safe::gradient::Gradient::new(
        skia_safe::gradient::Colors::new(&under_colors, None, TileMode::Clamp, None),
        skia_safe::gradient::Interpolation::default(),
    );
    under.set_shader(skia_safe::gradient::shaders::linear_gradient(
        (Point::new(0.0, h as f32 - sheen_h), Point::new(0.0, h as f32)),
        &gradient,
        None,
    ));
    canvas.draw_rect(rect, &under);

    // Волосяная кромка: без неё стекло сливается с фоном.
    let mut rim = Paint::default();
    rim.set_style(PaintStyle::Stroke);
    rim.set_stroke_width(1.5);
    rim.set_anti_alias(true);
    rim.set_color(Color::from_argb((glass.edge * 255.0) as u8, 255, 255, 255));
    canvas.draw_rrect(
        RRect::new_rect_xy(
            Rect::from_ltrb(0.75, 0.75, w as f32 - 0.75, h as f32 - 0.75),
            glass.radius - 0.75,
            glass.radius - 0.75,
        ),
        &rim,
    );

    canvas.restore();

    let info = ImageInfo::new((w, h), ColorType::RGBA8888, AlphaType::Premul, None);
    if !surface.read_pixels(&info, &mut out, (w * 4) as usize, (0, 0)) {
        out.fill(0);
    }
    out
}

/// Готовая капсула для нижней навигации: 1023×276 (341×92 pt при 3x).
pub fn dock_panel() -> (u32, u32, Vec<u8>) {
    let glass = Glass::dock_capsule();
    (glass.width, glass.height, render(glass))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(rgba: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * w + x) * 4) as usize;
        [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
    }

    #[test]
    fn капсула_прозрачна_по_углам_и_просвечивает_в_центре() {
        let rgba = render(Glass::dock_capsule());
        assert_eq!(px(&rgba, 1023, 0, 0)[3], 0, "угол прозрачный");
        let a = px(&rgba, 1023, 511, 138)[3];
        assert!(a > 100 && a < 230, "интерьер полупрозрачный, альфа {a}");
    }

    #[test]
    fn верх_светлее_низа() {
        let rgba = render(Glass::dock_capsule());
        let top = px(&rgba, 1023, 511, 6)[0] as i32;
        let bottom = px(&rgba, 1023, 511, 270)[0] as i32;
        assert!(top > bottom, "верх {top} светлее низа {bottom}");
    }

    #[test]
    fn кромка_видна_на_краю() {
        let rgba = render(Glass::dock_capsule());
        let edge = px(&rgba, 1023, 511, 1)[0] as i32;
        let inside = px(&rgba, 1023, 511, 30)[0] as i32;
        assert!(edge > inside, "кромка {edge} светлее интерьера {inside}");
    }

    #[test]
    fn капсула_имеет_размер_эталонного_дока() {
        let (w, h, rgba) = dock_panel();
        assert_eq!((w, h), (1023, 276));
        assert_eq!(rgba.len(), (w * h * 4) as usize);
    }
}
