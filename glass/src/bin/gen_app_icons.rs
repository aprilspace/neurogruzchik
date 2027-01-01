//! Генератор значков приложения для Android: рисует растры `glass::icon` и раскладывает
//! их по `app/android-res/mipmap-*`.
//!
//!   cargo run --bin gen_app_icons             # обновить значки в репозитории
//!   cargo run --bin gen_app_icons -- --preview /tmp/icon.png 512
//!
//! Плотности Android: mdpi 48, hdpi 72, xhdpi 96, xxhdpi 144, xxxhdpi 192 для обычного
//! значка; слои адаптивного значка — 108dp, то есть 108/162/216/324/432.

use std::path::PathBuf;

type Raster = (u32, u32, Vec<u8>);

fn save(path: &PathBuf, (w, h, data): Raster) {
    let image = image::RgbaImage::from_raw(w, h, data).expect("буфер RGBA");
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).expect("каталог mipmap");
    }
    image.save(path).expect("запись PNG");
    println!("{} {}x{}", path.display(), w, h);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--preview") {
        let out = args.get(1).cloned().unwrap_or_else(|| "/tmp/app-icon.png".into());
        let size: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(512);
        save(&PathBuf::from(out), glass::icon::app_icon(size));
        return;
    }

    let res = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("корень репозитория")
        .join("app/android-res");

    let densities = [
        ("mipmap-mdpi", 48u32, 108u32),
        ("mipmap-hdpi", 72, 162),
        ("mipmap-xhdpi", 96, 216),
        ("mipmap-xxhdpi", 144, 324),
        ("mipmap-xxxhdpi", 192, 432),
    ];
    for (dir, icon, layer) in densities {
        save(&res.join(dir).join("ic_launcher.png"), glass::icon::app_icon(icon));
        save(
            &res.join(dir).join("ic_launcher_background.png"),
            glass::icon::app_icon_background(layer),
        );
        save(
            &res.join(dir).join("ic_launcher_foreground.png"),
            glass::icon::app_icon_foreground(layer),
        );
        save(
            &res.join(dir).join("ic_launcher_monochrome.png"),
            glass::icon::app_icon_monochrome(layer),
        );
    }
}
