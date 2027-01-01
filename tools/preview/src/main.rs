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
    slint::platform::set_platform(Box::new(PreviewPlatform { window: window.clone() })).unwrap();

    let ui = MainWindow::new().unwrap();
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
    let mut buf = vec![Rgb8Pixel::default(); (w * h) as usize];
    let mut drawn = false;
    window.draw_if_needed(|renderer| {
        renderer.render(&mut buf, w as usize);
        drawn = true;
    });
    if !drawn {
        eprintln!("нечего рисовать: экран не запросил перерисовку");
    }
    let rgb: Vec<u8> = buf.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
    image::save_buffer(&out, &rgb, w, h, image::ColorType::Rgb8).unwrap();
    println!("сохранено {out} ({w}x{h})");
}
