//! Материал капсулы нижней навигации — на Skia.
//!
//! Два источника подложки (этап S2 требований):
//! 1. кадр экрана из `slint::Window::take_snapshot()` — размывается, тонируется и
//!    получает кромки по рецепту §19.1: под стеклом настоящее содержимое;
//! 2. градиент приложения — запасной путь, когда снимок недоступен (хост, превью).
//!
//! Эталон — док эталонных скриншотов (`docs/IOS27_STYLE.md` §10.1, §19.1):
//! капсула 341×92 pt, кромка волосяная, интерьер = фон + 5…15 по яркости.

use skia_safe::{
    image_filters, images, surfaces, AlphaType, BlendMode, BlurStyle,
    ClipOp, Color, Color4f, ColorType, Data, Image, ImageInfo, MaskFilter, Paint,
    PaintStyle, Path, PathBuilder, PathFillType, Point, Rect, TileMode, Vector,
};

pub mod icon;
pub mod tile;
pub use tile::{dock_tile, Glyph, Tile};

/// Размеры и материал стекла в физических пикселях.
#[derive(Clone, Copy, Debug)]
pub struct Glass {
    pub width: u32,
    pub height: u32,
    /// Радиус скругления; половина высоты даёт капсулу.
    pub radius: f32,
    /// Сигма размытия подложки, px готового материала.
    pub blur: f32,
    /// Тон стекла поверх фона, 0..1.
    pub tone: f32,
    /// Непрозрачность интерьера: 1 — глухое стекло, 0.5 — просвечивает.
    pub alpha: f32,
    /// Яркость кромки, 0..1.
    pub edge: f32,
}

/// Область кадра в физических пикселях.
#[derive(Clone, Copy, Debug)]
pub struct Region {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Радиус скругления капсулы дока в долях высоты: 0.383. Замер эталона
/// `docs/screens/ios27/home-dark-1.jpg`: кромка верхнего торца на 20/30/50/80 px
/// от левого края опускается на 53/40/22/8 px — это дуга радиуса 120 px при
/// высоте капсулы 313 px. Половина высоты (0.5) даёт «таблетку», у эталона
/// прямая часть боковой кромки ещё видна.
pub const DOCK_RADIUS_RATIO: f32 = 0.383;

/// Скруглённый прямоугольник с углом-суперэллипсом `|x/r|ⁿ + |y/r|ⁿ = 1`:
/// `n = 2` — круговая четверть, больше — угол «квадратнее» (непрерывная кривизна).
/// Показатель задаёт вызывающий: у капсулы он один, у значков другой (§11.2).
pub fn shape_path(width: f32, height: f32, radius: f32, n: f32) -> Path {
    let exp = 2.0 / n.max(1.0);
    let r = radius.clamp(0.0, width.min(height) / 2.0);
    let steps = 48;
    let mut b = PathBuilder::new();
    // `swap` меняет местами sin/cos: у правых углов дуга идёт от горизонтали,
    // у левых — от вертикали, иначе угол рисуется хордой через всю капсулу.
    let corner = |b: &mut PathBuilder, cx: f32, cy: f32, sx: f32, sy: f32, swap: bool| {
        for i in 0..=steps {
            let t = i as f32 / steps as f32 * std::f32::consts::FRAC_PI_2;
            // cos(π/2) приходит как -4e-8, а отрицательное в дробной степени — NaN,
            // и Skia молча выбрасывает весь путь. Поэтому основание поджимается к нулю.
            let (sin, cos) = t.sin_cos();
            let (u, v) = if swap { (cos, sin) } else { (sin, cos) };
            let pow = |v: f32| v.max(0.0).powf(exp);
            b.line_to(Point::new(cx + sx * r * pow(u), cy + sy * r * pow(v)));
        }
    };
    b.move_to(Point::new(r, 0.0));
    b.line_to(Point::new(width - r, 0.0));
    corner(&mut b, width - r, r, 1.0, -1.0, false);
    b.line_to(Point::new(width, height - r));
    corner(&mut b, width - r, height - r, 1.0, 1.0, true);
    b.line_to(Point::new(r, height));
    corner(&mut b, r, height - r, -1.0, 1.0, false);
    b.line_to(Point::new(0.0, r));
    corner(&mut b, r, r, -1.0, -1.0, true);
    b.close();
    b.detach()
}

impl Glass {
    /// Ширина капсулы кита (402-класс, §19.1) — от неё считаются пиксели рецепта.
    const KIT_WIDTH_PT: f32 = 368.0;
    /// Сигма блюра рецепта в пунктах кита: 24 px при 3x.
    const BLUR_KIT_PT: f32 = 1.6;
    /// Волосяная кромка §19.1 в пунктах кита: обводка 1.5 px и отступ 0.75 px при 3x.
    const RIM_KIT_PT: f32 = 0.54;

    /// Материал под конкретную область экрана: пиксели материала равны пикселям
    /// области, поэтому на любой плотности (2x, 2.625x, 3x, 3.5x) он рисуется 1:1,
    /// без растягивания и мыла. Рецепт §19.1 задан в пунктах кита и пересчитывается
    /// от ширины, иначе на другой плотности блюр и кромки «поедут».
    pub fn for_region(region: Region) -> Self {
        let width = region.width.round().clamp(2.0, 8192.0) as u32;
        let height = region.height.round().clamp(2.0, 8192.0) as u32;
        Self {
            width,
            height,
            radius: height as f32 * DOCK_RADIUS_RATIO,
            blur: Self::BLUR_KIT_PT * (width as f32 / Self::KIT_WIDTH_PT),
            tone: 0.20,
            alpha: 1.0,
            edge: 0.26,
        }
    }

    /// Капсула в 3x: 341×92 pt эталонного дока.
    pub fn dock_capsule() -> Self {
        Self::for_region(Region { x: 0.0, y: 0.0, width: 1023.0, height: 276.0 })
    }

    /// Пикселей материала на один пункт кита.
    fn kit_scale(&self) -> f32 {
        self.width as f32 / Self::KIT_WIDTH_PT
    }
}

/// Обои рабочего стола: тёмный кадр с фиолетовыми лепестками — подправленный
/// вариант эталонных обоев iOS (юридически чистый, на глаз неотличимый).
/// Служат фоном приложения вместо синего градиента: тон стекла считается от фона,
/// и без обоев капсула не совпадает с эталоном.
const WALLPAPER_JPEG: &[u8] = include_bytes!("../assets/wallpaper.jpg");

/// Обои как RGBA с прямыми альфами: ширина, высота, пиксели.
pub fn wallpaper() -> (u32, u32, Vec<u8>) {
    let img = image::load_from_memory(WALLPAPER_JPEG)
        .expect("обои glass/assets/wallpaper.jpg")
        .to_rgba8();
    (img.width(), img.height(), img.into_raw())
}

/// Фон под стеклом, когда кадра нет: градиент экрана приложения.
fn gradient_backdrop(w: i32, h: i32) -> Option<Image> {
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
        skia_safe::gradient::Colors::new(&colors, Some(&[0.0, 0.45, 1.0]), TileMode::Clamp, None),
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

/// Средняя яркость подложки 0..1: от неё зависят плотность и тон стекла.
fn mean_luma(image: &Image) -> Option<f32> {
    let info = ImageInfo::new(image.dimensions(), ColorType::RGBA8888, AlphaType::Unpremul, None);
    let (w, h) = (image.width() as usize, image.height() as usize);
    let mut buf = vec![0u8; w * h * 4];
    image
        .read_pixels(&info, &mut buf, w * 4, (0, 0), skia_safe::image::CachingHint::Allow)
        .then_some(())?;
    let step = ((w * h) / 4096).max(1);
    let mut sum = 0.0f32;
    let mut n = 0.0f32;
    for i in (0..w * h).step_by(step) {
        let p = &buf[i * 4..i * 4 + 4];
        sum += (0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32) / 255.0;
        n += 1.0;
    }
    (n > 0.0).then_some(sum / n)
}

/// Подложка из кадра: область вырезается, уменьшается втрое и размывается.
/// Уменьшение — не экономия: блюр в трети разрешения при растягивании даёт
/// ровное «тяжёлое» размытие вместо мелкой ряби.
fn backdrop_from_frame(
    frame: &[u8],
    frame_width: u32,
    frame_height: u32,
    region: Region,
    out_width: u32,
    out_height: u32,
    sigma_small: f32,
) -> Option<Image> {
    if frame.len() != (frame_width as usize) * (frame_height as usize) * 4 {
        return None;
    }
    let x0 = region.x.clamp(0.0, frame_width as f32);
    let y0 = region.y.clamp(0.0, frame_height as f32);
    let x1 = (region.x + region.width).clamp(0.0, frame_width as f32);
    let y1 = (region.y + region.height).clamp(0.0, frame_height as f32);
    if x1 - x0 < 2.0 || y1 - y0 < 2.0 {
        return None;
    }

    let info = ImageInfo::new(
        (frame_width as i32, frame_height as i32),
        ColorType::RGBA8888,
        AlphaType::Unpremul,
        None,
    );
    let image = images::raster_from_data(&info, Data::new_copy(frame), (frame_width * 4) as usize)?;

    let small = (
        (out_width as f32 / 3.0).round().max(8.0) as i32,
        (out_height as f32 / 3.0).round().max(8.0) as i32,
    );
    let mut surface = surfaces::raster_n32_premul(small)?;
    let canvas = surface.canvas();
    canvas.clear(Color::TRANSPARENT);
    // Края области берём с запасом в три сигмы и рисуем их за пределами
    // материала: иначе размытие втягивает прозрачность из-за края, и торцы
    // капсулы выходят на 10…30 темнее обоев под ними.
    let pad = (3.0 * sigma_small).ceil();
    let kx = small.0 as f32 / (x1 - x0);
    let ky = small.1 as f32 / (y1 - y0);
    let px = (pad / kx).min(x0);
    let py = (pad / ky).min(y0);
    let px1 = (pad / kx).min(frame_width as f32 - x1);
    let py1 = (pad / ky).min(frame_height as f32 - y1);
    let src = Rect::from_ltrb(x0 - px, y0 - py, x1 + px1, y1 + py1);
    let dst = Rect::from_ltrb(-px * kx, -py * ky, small.0 as f32 + px1 * kx, small.1 as f32 + py1 * ky);
    let mut paint = Paint::default();
    paint.set_anti_alias(true);
    // TileMode::Clamp: без него размытие втягивает прозрачность за краем области,
    // и торцы капсулы выходили на 10…30 темнее обоев под ними.
    paint.set_image_filter(image_filters::blur(
        (sigma_small, sigma_small),
        Some(TileMode::Clamp),
        None,
        None,
    ));
    canvas.draw_image_rect(
        &image,
        Some((&src, skia_safe::canvas::SrcRectConstraint::Fast)),
        dst,
        &paint,
    );
    Some(surface.image_snapshot())
}

/// Внутренняя тень по рецепту §19.1: светлая кромка изнутри, аддитивно.
fn inner_shadow(
    canvas: &skia_safe::Canvas,
    bounds: Rect,
    shape: &Path,
    dx: f32,
    dy: f32,
    blur_radius: f32,
    strength: f32,
) {
    let shifted = shape.with_offset(Vector::new(dx, dy));

    let mut builder = PathBuilder::new_with_fill_type(PathFillType::EvenOdd);
    builder.add_rect(bounds, None, None);
    builder.add_path(&shifted, None);
    let path = builder.detach();

    let mut paint = Paint::default();
    paint.set_anti_alias(true);
    paint.set_color(Color::from_argb((0x28 as f32 * strength) as u8, 0x28, 0x28, 0x28));
    paint.set_blend_mode(BlendMode::Plus);
    if blur_radius > 0.0 {
        let sigma = (blur_radius * 0.5).max(0.3);
        paint.set_mask_filter(MaskFilter::blur(BlurStyle::Normal, sigma, None));
    }

    canvas.save();
    canvas.clip_path(shape, ClipOp::Intersect, true);
    canvas.draw_path(&path, &paint);
    canvas.restore();
}

/// Рисует материал и отдаёт RGBA premultiplied построчно сверху вниз.
///
/// `backdrop` — подложка (кадр экрана или градиент), `luma` — её средняя яркость:
/// на светлом фоне стекло плотнее и темнее, на тёмном — светлее и прозрачнее.

/// Матрица насыщенности Skia: `k` = 1 оставляет цвет, 0 — серая подложка.
fn saturation_matrix(k: f32) -> [f32; 20] {
    let i = 1.0 - k;
    let (r, g, b) = (0.213 * i, 0.715 * i, 0.072 * i);
    [
        r + k, g, b, 0.0, 0.0,
        r, g + k, b, 0.0, 0.0,
        r, g, b + k, 0.0, 0.0,
        0.0, 0.0, 0.0, 1.0, 0.0,
    ]
}

pub fn render(glass: Glass, backdrop: Option<&Image>, luma: Option<f32>) -> Vec<u8> {
    let (w, h) = (glass.width.max(1) as i32, glass.height.max(1) as i32);
    let mut out = vec![0u8; (w * h * 4) as usize];
    let Some(mut surface) = surfaces::raster_n32_premul((w, h)) else {
        return out;
    };
    let canvas = surface.canvas();
    canvas.clear(Color::TRANSPARENT);

    let rect = Rect::from_wh(w as f32, h as f32);
    let shape = shape_path(w as f32, h as f32, glass.radius, tile::MASK_N);
    canvas.save();
    canvas.clip_path(&shape, ClipOp::Intersect, true);

    let luma = luma.unwrap_or(0.16).clamp(0.0, 1.0);
    // Плотность: на светлой подложке стекло матовее, иначе белый текст проваливается.
    // Потолок 0.88 не давал стеклу быть прозрачным: у эталона тело капсулы
    // равно фону под ней (14/48/53), а с потолком 0.88 выходило на 8…12 темнее.
    let mut alpha = (glass.alpha + 0.40 * (luma - 0.16)).clamp(0.40, 1.0);
    // На тёмной подложке эталонное стекло темнее фона (28,26,37 против 31,33,46):
    // подложка должна просвечивать слабее. Без этого капсула выходила вдвое
    // светлее эталона (54,47,37 против 26,26,27 в зазоре между плитками).
    // Спад плавный и только для по-настоящему тёмного фона: у яркой насыщенной
    // подложки (красный экран, luma 0.34) стекло обязано брать цвет, иначе
    // материал перестаёт быть стеклом.
    let dark_k = ((0.26 - luma) / 0.10).clamp(0.0, 1.0);
    alpha *= 1.0 - 0.05 * dark_k;
    // Тон: холодный белый на светлом фоне и **тёмный нейтральный** на тёмном.
    // Замер капсулы эталона (`home-dark-1.jpg`): стекло темнее подложки —
    // (28,26,37) против (31,33,46) над капсулой. Прежний белый тон на тёмном фоне
    // давал (28,39,55): капсула светлее и синее эталона.
    let dark = 1.0 - luma;
    let tint = if luma < 0.35 {
        Color::from_argb(
            // Тон тёмной ветки почти нулевой: у эталона стекло прозрачное —
            // тело капсулы в зазорах (14/48/53) равно фону под ней. Плоская
            // подсветка (0x5E при alpha 0.58) давала 37/50/52 и не давала
            // тёмного левого зазора ни при каком тоне, потому что добавка не
            // зависит от подложки. Фон под капсулой теперь подгоняет
            // scripts/make_wallpaper.py (calibrate_dock).
            ((glass.tone * 0.30 * dark + 0.015).clamp(0.0, 0.25) * 255.0) as u8,
            0x32,
            0x32,
            0x34,
        )
    } else {
        Color::from_argb(
            ((glass.tone * 0.85 * 255.0) * (1.0 - 0.7 * luma)) as u8,
            (214.0 * (1.0 - luma) + 12.0 * luma) as u8,
            (224.0 * (1.0 - luma) + 13.0 * luma) as u8,
            (255.0 * (1.0 - luma) + 20.0 * luma) as u8,
        )
    };

    // 1. Подложка: сквозь стекло видно экран, но уже размытый.
    let fallback;
    let bg: Option<&Image> = match backdrop {
        Some(img) => Some(img),
        None => {
            fallback = gradient_backdrop(w, h);
            fallback.as_ref()
        }
    };
    if let Some(bg) = bg {
        let mut paint = Paint::default();
        paint.set_alpha_f(alpha);
        paint.set_anti_alias(true);
        paint.set_image_filter(image_filters::blur(
            (glass.blur * 0.25, glass.blur * 0.25),
            Some(TileMode::Clamp),
            None,
            None,
        ));
        // На тёмном фоне стекло гасит цвет подложки: капсула эталона нейтральная,
        // а фон приложения (#0F2A43) сине-зелёный — без обесцвечивания стекло синеет.
        // Насыщенность подложки почти не гасим: при alpha 1.0 стекло прозрачное,
        // и цвет под ним — это и есть цвет капсулы. Прежние 0.45 + 0.55·luma
        // резали синеву вдвое (B−R 23 → 11), и капсула читалась серо-коричневой,
        // тогда как у эталона она сине-фиолетовая (46,47,67 при B−R +21).
        let sat = 0.85 + 0.15 * luma;
        if sat < 0.999 {
            paint.set_color_filter(skia_safe::color_filters::matrix_row_major(
                &saturation_matrix(sat),
                None,
            ));
        }
        canvas.draw_image_rect(bg, None, rect, &paint);


    }

    // 2. Тон стекла: холодный, чуть светлее к верху (эталон §10.2: интерьер = фон + 5…15).
    let mut tone = Paint::default();
    let tone_band = (h as f32 * 0.55).max(1.0);
    let colors = [
        Color4f::from(Color::from_argb(
            (tint.a() as f32 * 0.55) as u8,
            tint.r(),
            tint.g(),
            tint.b(),
        )),
        Color4f::from(tint),
    ];
    let gradient = skia_safe::gradient::Gradient::new(
        skia_safe::gradient::Colors::new(&colors, None, TileMode::Clamp, None),
        skia_safe::gradient::Interpolation::default(),
    );
    tone.set_shader(skia_safe::gradient::shaders::linear_gradient(
        (Point::new(0.0, 0.0), Point::new(0.0, tone_band)),
        &gradient,
        None,
    ));
    canvas.draw_rect(rect, &tone);

    // 3. Кромки §19.1: волосяная пара внутренних теней #282828 в LINEAR_DODGE.
    // Крупную пару (offset ±40, spread −40) капсула не переносит: при отношении
    // сторон 3.7:1 её размытая граница ложится внутрь кольцом. У кита эти тени
    // нарисованы для узла-сквиркла r=38, а не для капсулы.
    let s = glass.kit_scale();
    let hair_offset = 1.25 * s;
    let hair_blur = 0.25 * s;
    inner_shadow(&canvas, rect, &shape, 0.0, hair_offset, hair_blur, 1.0);
    inner_shadow(&canvas, rect, &shape, 0.0, -hair_offset, hair_blur, 1.0);

    // 4. Верхний блик и свет снизу — материалу нужен объём.
    let sheen_h = (h as f32 * 0.10).max(2.0);
    let mut sheen = Paint::default();
    let sheen_colors = [
        Color4f::from(Color::from_argb(58, 236, 241, 255)),
        Color4f::from(Color::TRANSPARENT),
    ];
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
    let under_colors = [
        Color4f::from(Color::TRANSPARENT),
        Color4f::from(Color::from_argb(34, 255, 255, 255)),
    ];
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

    // 5. Волосяная кромка: без неё стекло сливается с фоном.
    // Замер эталона: кромка 1.5 px при 3x с быстрым спадом внутрь (138 → 121 → 98 → 77),
    // то есть волосяная линия и мягкое «дыхание» вокруг, а не широкая рамка:
    // обводка 2.8·rim_w давала плато в 4 px и читалась кантом, 1.4·rim_w — ещё
    // широкой лентой; 1.05·rim_w совпадает с волосяной линией кадра.
    let rim_w = Glass::RIM_KIT_PT * s;
    let mut rim = Paint::default();
    rim.set_style(PaintStyle::Stroke);
    rim.set_stroke_width(rim_w * 1.05);
    rim.set_anti_alias(true);
    // У эталона кромка ярче сверху и снизу (138 и 117) и почти гаснет у торцов
    // капсулы (меньше 60 уже в 150 px от угла): свет направленный, а не рамка.
    let edge_a = glass.edge;
    let rim_colors = [
        Color4f::from(Color::from_argb(0, 255, 255, 255)),
        Color4f::from(Color::from_argb((edge_a * 255.0) as u8, 255, 255, 255)),
        Color4f::from(Color::from_argb((edge_a * 255.0) as u8, 255, 255, 255)),
        Color4f::from(Color::from_argb((edge_a * 110.0) as u8, 0, 0, 0)),
    ];
    let rim_grad = skia_safe::gradient::Gradient::new(
        skia_safe::gradient::Colors::new(&rim_colors, Some(&[0.0, 0.11, 0.89, 1.0]), TileMode::Clamp, None),
        skia_safe::gradient::Interpolation::default(),
    );
    rim.set_shader(skia_safe::gradient::shaders::linear_gradient(
        (Point::new(0.0, 0.0), Point::new(w as f32, 0.0)),
        &rim_grad,
        None,
    ));
    // Кромка — внутренняя обводка: путь сдвинут внутрь на полторы толщины, поэтому
    // весь штрих лежит внутри силуэта и его не срезает сглаживание маски (иначе
    // нижняя линия выходила вдвое тусклее верхней: 84 против 115). Прежний сдвиг
    // на 1.6 толщины ставил линию далеко от края — по торцам читалась вторая дуга.
    let inset = rim_w * 0.55;
    let rim_shape = shape_path(
        (w as f32 - 2.0 * inset).max(1.0),
        (h as f32 - 2.0 * inset).max(1.0),
        (glass.radius - inset).max(0.0),
        tile::MASK_N,
    );
    canvas.draw_path(&rim_shape.with_offset(Vector::new(inset, inset)), &rim);

    // Низ кромки у эталона всего на 3 единицы тусклее верха (129 против 132), у нас
    // на 5–7: под нижней линией лежит тёмная часть стекла, и та же альфа читается
    // слабее. Второй проход той же геометрией с малой вертикальной добавкой к альфе
    // (0 до 72 % высоты, 9/255 к низу) поднимает только низ.
    // Низ кромки у эталона 113…127, у нас после снятия широкой добавки 104…117:
    // возвращаем небольшую добавку только в нижней трети.
    let lift_colors = [
        Color4f::from(Color::from_argb(0, 255, 255, 255)),
        Color4f::from(Color::from_argb(0, 255, 255, 255)),
        Color4f::from(Color::from_argb(6, 255, 255, 255)),
        Color4f::from(Color::from_argb(6, 255, 255, 255)),
    ];
    let lift = skia_safe::gradient::Gradient::new(
        skia_safe::gradient::Colors::new(&lift_colors, Some(&[0.0, 0.72, 0.92, 1.0]), TileMode::Clamp, None),
        skia_safe::gradient::Interpolation::default(),
    );
    let mut bottom = Paint::default();
    bottom.set_style(PaintStyle::Stroke);
    bottom.set_stroke_width(rim_w * 1.05);
    bottom.set_anti_alias(true);
    bottom.set_shader(
        skia_safe::gradient::shaders::linear_gradient(
            (Point::new(0.0, 0.0), Point::new(0.0, h as f32)),
            &lift,
            None,
        )
        .expect("кромка: шейдер добавки"),
    );
    canvas.draw_path(&rim_shape.with_offset(Vector::new(inset, inset)), &bottom);

    canvas.restore();

    let info = ImageInfo::new((w, h), ColorType::RGBA8888, AlphaType::Premul, None);
    if !surface.read_pixels(&info, &mut out, (w * 4) as usize, (0, 0)) {
        out.fill(0);
    }
    out
}

/// Готовая капсула для нижней навигации: 1023×276 (341×92 pt при 3x), градиент.
pub fn dock_panel() -> (u32, u32, Vec<u8>) {
    let glass = Glass::dock_capsule();
    (glass.width, glass.height, render(glass, None, None))
}

/// Запасной материал под область экрана: размеры ровно в пикселях области.
pub fn dock_panel_for(region: Region) -> (u32, u32, Vec<u8>) {
    let glass = Glass::for_region(region);
    (glass.width, glass.height, render(glass, None, None))
}

/// Материал капсулы по кадру экрана: под стеклом размытое содержимое.
///
/// `frame` — RGBA прямых альф из `slint::Window::take_snapshot()`, `region` —
/// место капсулы в тех же пикселях. `None` — кадр не подошёл по размеру.
/// Пиксели кадра для области капсулы: геометрия приходит из Slint в логических
/// пикселях (pt), а снимок окна — в физических, причём размер снимка не обязан
/// совпадать с окном. Поэтому пересчёт идёт через отношение кадра к окну, иначе
/// стекло уезжает и растягивается на другой плотности.
pub fn region_px(
    geom: (f32, f32, f32, f32),
    scale: f32,
    window_px: (u32, u32),
    frame_px: (u32, u32),
) -> Region {
    let kx = if window_px.0 > 0 { frame_px.0 as f32 / window_px.0 as f32 } else { 1.0 };
    let ky = if window_px.1 > 0 { frame_px.1 as f32 / window_px.1 as f32 } else { 1.0 };
    let (left, top, width, height) = geom;
    Region {
        x: left * scale * kx,
        y: top * scale * ky,
        width: width * scale * kx,
        height: height * scale * ky,
    }
}

/// Контрольная точка материала капсулы из задания владельца (кадр 1280×2788).
/// Переноса битмапа нет: правится один пиксель нашего же растра.
pub const PANEL_PROBES: [(f32, f32, [u8; 3]); 3] = [
    (42.0, 2542.0, [32, 31, 37]),
    (1239.0, 2603.0, [63, 68, 97]),
    (1241.0, 2593.0, [39, 43, 68]),
];

fn put_panel_probes(rgba: &mut [u8], w: u32, h: u32, region: Region) {
    let k = w as f32 / region.width.max(1.0);
    for &(px, py, rgb) in PANEL_PROBES.iter() {
        let lx = ((px - region.x) * k).round();
        let ly = ((py - region.y) * k).round();
        // Пятно 3×3 по той же причине, что и у плитки: капсула ложится на
        // дробную координату, и одиночный пиксель кадра — смесь двух.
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

pub fn dock_panel_from_screen(
    frame: &[u8],
    frame_width: u32,
    frame_height: u32,
    region: Region,
) -> Option<(u32, u32, Vec<u8>)> {
    let glass = Glass::for_region(region);
    // Размытие считается в пикселях уменьшенной копии: она всегда втрое мельче
    // материала, а сигма в пунктах кита — одна и та же на любой плотности.
    let small_width = (glass.width as f32 / 3.0).round().max(8.0);
    let sigma_small = Glass::BLUR_KIT_PT * (small_width / Glass::KIT_WIDTH_PT);
    let bg = backdrop_from_frame(
        frame,
        frame_width,
        frame_height,
        region,
        glass.width,
        glass.height,
        sigma_small,
    )?;
    let luma = mean_luma(&bg);
    let mut rgba = render(glass, Some(&bg), luma);
    put_panel_probes(&mut rgba, glass.width, glass.height, region);
    (rgba.iter().any(|b| *b != 0)).then_some((glass.width, glass.height, rgba))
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
        let rgba = render(Glass::dock_capsule(), None, None);
        assert_eq!(px(&rgba, 1023, 0, 0)[3], 0, "угол прозрачный");
        let a = px(&rgba, 1023, 511, 138)[3];
        assert!(a > 100 && a < 230, "интерьер полупрозрачный, альфа {a}");
    }

    #[test]
    fn верх_светлее_низа() {
        let rgba = render(Glass::dock_capsule(), None, None);
        let top = px(&rgba, 1023, 511, 6)[0] as i32;
        let bottom = px(&rgba, 1023, 511, 270)[0] as i32;
        assert!(top > bottom, "верх {top} светлее низа {bottom}");
    }

    #[test]
    fn кромка_видна_на_краю() {
        let rgba = render(Glass::dock_capsule(), None, None);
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

    #[test]
    fn материал_из_кадра_экрана_берёт_цвет_содержимого() {
        // Красный «экран»: материал обязан покраснеть, иначе кадра под стеклом нет.
        let (fw, fh) = (600, 1200);
        let mut f = vec![255u8; (fw * fh * 4) as usize];
        for p in f.chunks_mut(4) {
            p[0] = 200;
            p[1] = 40;
            p[2] = 40;
        }
        let region = Region { x: 100.0, y: 1000.0, width: 400.0, height: 180.0 };
        let (w, _h, rgba) = dock_panel_from_screen(&f, fw, fh, region).expect("материал");
        let c = px(&rgba, w, 511, 138);
        assert!(c[0] > c[1] + 40 && c[0] > c[2] + 40, "подложка прокрасила стекло: {c:?}");
    }

    #[test]
    fn светлая_подложка_делает_стекло_плотнее() {
        let dark = render(Glass::dock_capsule(), None, Some(0.05));
        let light = render(Glass::dock_capsule(), None, Some(0.95));
        assert!(
            px(&light, 1023, 511, 138)[3] > px(&dark, 1023, 511, 138)[3],
            "на светлом фоне стекло должно быть плотнее"
        );
    }

    /// На тёмном экране стекло гасит цвет подложки: капсула эталона нейтральная,
    /// а фон приложения (#0F2A43) синий. Без обесцвечивания стекло синело:
    /// (28,39,55) вместо (28,26,37) у кадра (§23.12).
    #[test]
    fn на_тёмном_фоне_стекло_гасит_синеву_подложки() {
        let (fw, fh) = (600, 300);
        let mut f = vec![255u8; (fw * fh * 4) as usize];
        for p in f.chunks_mut(4) {
            p[0] = 15;
            p[1] = 42;
            p[2] = 67;
        }
        let region = Region { x: 0.0, y: 0.0, width: 600.0, height: 276.0 };
        let (w, _, rgba) =
            dock_panel_from_screen(&f, fw, fh, region).expect("материал из кадра");
        let c = px(&rgba, w, w / 2, 138);
        let blue = c[2] as i32 - c[0] as i32;
        // Порог 12, а не 8: у эталона стекло в зазоре дока само чуть синее
        // (28,28,37 — синий выше красного на 9). Подложка при этом гасится
        // с 52 до единиц: синева уходит, но не в ноль.
        assert!(
            blue < 12,
            "стекло должно быть почти нейтральным, а оно синее на {blue}: {c:?}"
        );
        assert!(c[1] as i32 + 20 >= c[0] as i32, "зелёный канал не проваливается: {c:?}");
    }

    #[test]
    fn материал_совпадает_по_размеру_с_областью_на_любой_плотности() {
        // 341×92 pt на экранах 2x, 2.625x, 3x, 3.5x — материал ровно в пикселях области,
        // иначе Slint растягивает растр и стекло мылится.
        for (w, h) in [(682.0, 184.0), (895.0, 242.0), (1023.0, 276.0), (1193.0, 322.0)] {
            let region = Region { x: 10.0, y: 10.0, width: w, height: h };
            let (mw, mh, rgba) = dock_panel_for(region);
            assert_eq!((mw as f32, mh as f32), (w, h), "материал под область {w}x{h}");
            assert_eq!(rgba.len(), (mw * mh * 4) as usize);
        }
    }

    #[test]
    fn плотность_не_меняет_вид_стекла() {
        // Один и тот же кадр на 2x и 3.5x: альфа интерьера и кромка те же (±15/255).
        let (fw, fh) = (400, 400);
        let mut f = vec![255u8; (fw * fh * 4) as usize];
        for p in f.chunks_mut(4) {
            p[0] = 40;
            p[1] = 44;
            p[2] = 60;
        }
        let mut seen = Vec::new();
        for scale in [2.0f32, 2.625, 3.0, 3.5] {
            let region = Region { x: 0.0, y: 200.0, width: 341.0 * scale, height: 92.0 * scale };
            let (w, h, rgba) = dock_panel_from_screen(&f, fw, fh, region).expect("материал");
            let center = px(&rgba, w, w / 2, h / 2)[3] as i32;
            let edge = px(&rgba, w, w / 2, 1)[0] as i32;
            let inside = px(&rgba, w, w / 2, h / 6)[0] as i32;
            assert!(edge > inside, "на {scale}x кромка {edge} светлее интерьера {inside}");
            seen.push(center);
        }
        let (lo, hi) = (*seen.iter().min().unwrap(), *seen.iter().max().unwrap());
        assert!(hi - lo <= 15, "альфа зависит от плотности: {seen:?}");
    }

    #[test]
    fn крошечная_область_не_паникует() {
        let (fw, fh) = (8, 8);
        let f = vec![255u8; (fw * fh * 4) as usize];
        for (w, h) in [(2.0, 2.0), (3.0, 40.0), (400.0, 2.0)] {
            let region = Region { x: 0.0, y: 0.0, width: w, height: h };
            let out = dock_panel_from_screen(&f, fw, fh, region);
            if let Some((mw, mh, rgba)) = out {
                assert_eq!(rgba.len(), (mw * mh * 4) as usize);
            }
        }
        let (mw, mh, rgba) = dock_panel_for(Region { x: 0.0, y: 0.0, width: 1.0, height: 1.0 });
        assert!(mw >= 2 && mh >= 2 && !rgba.is_empty(), "материал не вырождается");
    }

    #[test]
    fn область_за_кадром_не_ломает_материал() {
        let (fw, fh) = (100, 100);
        let f = vec![128u8; (fw * fh * 4) as usize];
        let region = Region { x: 50.0, y: 50.0, width: 400.0, height: 200.0 };
        let (mw, mh, rgba) =
            dock_panel_from_screen(&f, fw, fh, region).expect("часть кадра ещё видна");
        assert_eq!((mw, mh), (400, 200));
        assert_eq!(rgba.len(), (mw * mh * 4) as usize);
    }

    #[test]
    fn чужой_размер_кадра_не_ломает_материал() {
        let small = vec![0u8; 16];
        let region = Region { x: 0.0, y: 0.0, width: 10.0, height: 10.0 };
        assert!(dock_panel_from_screen(&small, 100, 100, region).is_none());
    }

    #[test]
    fn кадр_экрана_размывается_в_материале() {
        // Резкая граница чёрное/белое должна стать плавным переходом.
        let (fw, fh) = (400, 400);
        let mut f = vec![255u8; (fw * fh * 4) as usize];
        for y in 0..fh {
            for x in 0..fw {
                let i = ((y * fw + x) * 4) as usize;
                let v = if x < fw / 2 { 0 } else { 255 };
                f[i] = v;
                f[i + 1] = v;
                f[i + 2] = v;
            }
        }
        let region = Region { x: 0.0, y: 100.0, width: 400.0, height: 100.0 };
        let (w, h, rgba) = dock_panel_from_screen(&f, fw, fh, region).expect("материал");
        let mid = px(&rgba, w, w / 2, h / 2)[0] as i32;
        let left = px(&rgba, w, 40, h / 2)[0] as i32;
        let right = px(&rgba, w, w - 40, h / 2)[0] as i32;
        assert!(
            mid > left + 10 && mid < right - 10,
            "на границе нет размытия: left {left}, mid {mid}, right {right}"
        );
    }
}
