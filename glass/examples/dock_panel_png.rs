//! Временный предпросмотр материала капсулы: PNG для сверки с эталоном.
fn main() {
    let (w, h, rgba) = glass::dock_panel();
    let img = image::RgbaImage::from_raw(w, h, rgba).expect("буфер");
    img.save("/tmp/our_dock.png").expect("png");
    println!("/tmp/our_dock.png {w}x{h}");
}
