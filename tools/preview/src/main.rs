//! Растеризация главного экрана в PNG для проверки глазами и сравнения с эталоном.
//! Запуск: cargo run -p ios27-preview -- [ширина] [высота] [файл]
use std::rc::Rc;

use slint::platform::software_renderer::MinimalSoftwareWindow;
use slint::Rgb8Pixel;
use slint::platform::{Platform, PlatformError, WindowAdapter};
use slint::PhysicalSize;

slint::include_modules!();

struct PreviewPlatform {
    window: Rc<MinimalSoftwareWindow>,
}

impl Platform for PreviewPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.window.clone())
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let w: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(1125);
    let h: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(2436);
    let out = args.get(3).cloned().unwrap_or_else(|| "ios27-home.png".into());

    let window = MinimalSoftwareWindow::new(Default::default());
    // Плотность экрана: окно задаётся в физических пикселях, поэтому SCALE=3 —
    // это рендер как на телефоне 3x (края иконок и волосяные линии видно настоящими).
    let scale: f32 = std::env::var("SCALE").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0);
    if scale != 1.0 {
        window.dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: scale });
    }
    slint::platform::set_platform(Box::new(PreviewPlatform { window: window.clone() })).unwrap();

    let ui = MainWindow::new().unwrap();
    // Обои — тот же фон, что в APK: без них тон стекла не совпадёт с эталоном.
    let (ww, wh, wrgba) = glass::wallpaper();
    let wp = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&wrgba, ww, wh);
    ui.set_wallpaper(slint::Image::from_rgba8(wp));
    if let Ok(n) = std::env::var("SCREEN").map(|v| v.parse::<i32>()) {
        if let Ok(n) = n { ui.set_screen(n); }
    }
    if let Ok(v) = std::env::var("NAV_LABELS") {
        ui.set_nav_labels(v != "0");
    }
    // масштаб задаётся размером окна: рисуем сразу в физических пикселях
    window.set_size(PhysicalSize::new(w, h));
    let _ = &ui;
    ui.show().unwrap();

    let size = PhysicalSize::new(w, h);
    window.set_size(size);

    // Плитки-иконки капсулы: та же функция, что в APK (glass::dock_tile), поэтому
    // превью показывает настоящий растр и настоящие края.
    let tile_pt = ui.get_dock_tile_pt();
    // Те же доли раскладки, что в app.slint: по ним плитка знает свой угол в кадре
    // и ставит контрольные точки владельца.
    let tile_origin = |index: usize| -> (f32, f32) {
        let w = ui.get_dock_w() * scale;
        let tile = w * 0.1748;
        let pad = w * 0.0445;
        let gap = w * 0.0706;
        (
            ui.get_dock_left() * scale + pad + index as f32 * (tile + gap),
            ui.get_dock_top() * scale + (ui.get_dock_h() * scale - tile) / 2.0,
        )
    };
    let active = ui.get_dock_active();
    let make = |glyph: glass::Glyph, tint: [u8; 3], index: i32| {
        let (tw, th, rgba) = glass::dock_tile(glass::Tile {
            origin: tile_origin(index as usize),
            size_pt: tile_pt,
            scale,
            glyph,
            tint,
            active: index == active,
        });
        let buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&rgba, tw, th);
        slint::Image::from_rgba8_premultiplied(buffer)
    };
    // TILES=0 — капсула без плиток: по разнице с обычным кадром сверка берёт
    // точные границы плиток, а не ищет их по перепаду яркости.
    if std::env::var("TILES").map(|v| v != "0").unwrap_or(true) {
        ui.set_dock_tile0(make(glass::Glyph::Home, [0xF2, 0xC1, 0x4E], 0));
        ui.set_dock_tile1(make(glass::Glyph::Rolls, [0x30, 0xD1, 0x58], 1));
        ui.set_dock_tile2(make(glass::Glyph::Tasks, [0x0A, 0x84, 0xFF], 2));
        ui.set_dock_tile3(make(glass::Glyph::More, [0xBF, 0x5A, 0xF2], 3));
    }
    println!("плитки: {tile_pt:.2} pt, плотность {scale}");
    println!(
        "док: left {:.2} top {:.2} w {:.2} h {:.2} pt",
        ui.get_dock_left(),
        ui.get_dock_top(),
        ui.get_dock_w(),
        ui.get_dock_h()
    );
    let mut buf = vec![Rgb8Pixel::default(); (w * h) as usize];
    let mut drawn = false;
    window.draw_if_needed(|renderer| {
        renderer.render(&mut buf, w as usize);
        drawn = true;
    });
    if !drawn {
        eprintln!("нечего рисовать: экран не запросил перерисовку");
    }
    // Стекло капсулы как в APK: сначала кадр без капсулы, из него материал,
    // потом второй кадр уже с материалом под иконками.
    if std::env::var("GLASS").map(|v| v != "0").unwrap_or(true) {
        ui.set_glass_probe(true);
        window.request_redraw();
        window.draw_if_needed(|renderer| {
            renderer.render(&mut buf, w as usize);
        });
        // Кадр без капсулы сохраняем по PROBE_OUT: по нему сверка считает маску
        // капсулы как разницу двух кадров, а не по яркости кромки на обоях.
        if let Ok(path) = std::env::var("PROBE_OUT") {
            let flat: Vec<u8> = buf.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
            image::save_buffer(&path, &flat, w, h, image::ColorType::Rgb8).ok();
        }
        let frame: Vec<u8> = buf.iter().flat_map(|p| [p.r, p.g, p.b, 255]).collect();
        // Как в APK: геометрия из Slint — в pt, кадр — в физических пикселях.
        let geom = (
            ui.get_dock_left(),
            ui.get_dock_top(),
            ui.get_dock_w(),
            ui.get_dock_h(),
        );
        let region = glass::region_px(geom, scale, (w, h), (w, h));
        if let Some((gw, gh, rgba)) = glass::dock_panel_from_screen(&frame, w, h, region) {
            let buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&rgba, gw, gh);
            ui.set_glass_nav(slint::Image::from_rgba8_premultiplied(buffer));
            println!("стекло: материал {gw}x{gh} из кадра {}x{}", w, h);
        } else {
            println!("стекло: материал не собрался, остаётся заливка");
        }
        ui.set_glass_probe(false);
        window.request_redraw();
        window.draw_if_needed(|renderer| {
            renderer.render(&mut buf, w as usize);
        });
    }

    let rgb: Vec<u8> = buf.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
    image::save_buffer(&out, &rgb, w, h, image::ColorType::Rgb8).unwrap();
    println!("сохранено {out} ({w}x{h})");
}
