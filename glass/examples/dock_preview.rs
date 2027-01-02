//! Временный предпросмотр штампов дока: четыре глифа в ряд на тёмном фоне.
use glass::tile::{dock_tile, Glyph, Tile};

fn main() {
    let scale = 3.0f32;
    let tiles: Vec<_> = [Glyph::Home, Glyph::Rolls, Glyph::Tasks, Glyph::More]
        .into_iter()
        .map(|glyph| {
            dock_tile(Tile { size_pt: 60.06, scale, glyph, tint: [0xF2, 0xC1, 0x4E], active: false })
        })
        .collect();
    let (tw, th, _) = tiles[0];
    let gap = 12u32;
    let w = tiles.len() as u32 * tw + gap * (tiles.len() as u32 + 1);
    let h = th + gap * 2;
    let mut out = image::RgbaImage::from_pixel(w, h, image::Rgba([15, 15, 17, 255]));
    for (i, (iw, ih, data)) in tiles.iter().enumerate() {
        let img = image::RgbaImage::from_raw(*iw, *ih, data.clone()).expect("тайл");
        let x = gap + i as u32 * (tw + gap);
        image::imageops::overlay(&mut out, &img, x as i64, gap as i64);
    }
    out.save("/tmp/dock_glyphs.png").expect("png");
    println!("/tmp/dock_glyphs.png {w}x{h}");
}
