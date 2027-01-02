//! Сверка капсулы с кадром эталона (§23.12): собирает стекло и плитки в один растр
//! в пикселях кадра `docs/screens/ios27/home-dark-1.jpg` — капсула 1201×315 px,
//! плитка 208 px. Результат кладут рядом с обрезкой кадра (x 45…1246, y 2434…2749)
//! и сравнивают точки замера из §23.12.
//!
//!   cargo run --example dock_compare -- /tmp/our_dock.png [активная_плитка 0..3]

use std::path::PathBuf;

/// Капсула в пикселях кадра эталона и её ширина в пунктах (376.7 pt).
const CAPSULE_PX: (f32, f32) = (1201.0, 315.0);
const CAPSULE_PT: f32 = 376.7;
/// Доли §23.2: поле, зазор и плитка в ширине капсулы.
const PAD: f32 = 0.0514;
const GAP: f32 = 0.0876;
const TILE: f32 = 0.1586;

fn main() {
    let mut args = std::env::args().skip(1);
    let out = args.next().unwrap_or_else(|| "/tmp/our_dock.png".into());
    let active: usize = args.next().and_then(|a| a.parse().ok()).unwrap_or(0);

    let (w, h) = CAPSULE_PX;
    let scale = w / CAPSULE_PT;

    let (mw, mh, material) = glass::dock_panel_for(glass::Region {
        x: 0.0,
        y: 0.0,
        width: w,
        height: h,
    });

    // Подложка «как экран приложения»: тёмно-синий градиент #0F2A43 → #153253.
    let mut canvas = image::RgbaImage::new(mw, mh);
    for (_, y, p) in canvas.enumerate_pixels_mut() {
        let t = y as f32 / mh as f32;
        *p = image::Rgba([
            (15.0 + 6.0 * t) as u8,
            (42.0 + 10.0 * t) as u8,
            (67.0 + 16.0 * t) as u8,
            255,
        ]);
    }
    let glass = image::RgbaImage::from_raw(mw, mh, material).expect("стекло капсулы");
    image::imageops::overlay(&mut canvas, &glass, 0, 0);

    let size_pt = w * TILE / scale;
    let tile_px = (size_pt * scale).round();
    let glyphs = [
        (glass::Glyph::Home, [0xF2u8, 0xC1, 0x4E]),
        (glass::Glyph::Rolls, [0x30, 0xD1, 0x58]),
        (glass::Glyph::Tasks, [0x0A, 0x84, 0xFF]),
        (glass::Glyph::More, [0xBF, 0x5A, 0xF2]),
    ];
    let pad = w * PAD;
    let gap = w * GAP;
    for (i, (glyph, tint)) in glyphs.iter().enumerate() {
        let (tw, th, rgba) = glass::dock_tile(glass::Tile {
            size_pt,
            scale,
            glyph: *glyph,
            tint: *tint,
            active: i == active,
        });
        let tile = image::RgbaImage::from_raw(tw, th, rgba).expect("плитка");
        let x = (pad + i as f32 * (tile_px + gap)).round() as i64;
        let y = ((h - tile_px) / 2.0).round() as i64;
        image::imageops::overlay(&mut canvas, &tile, x, y);
    }

    canvas.save(PathBuf::from(&out)).expect("запись PNG");
    println!("{out} {}x{} плитка {tile_px}", canvas.width(), canvas.height());
}
