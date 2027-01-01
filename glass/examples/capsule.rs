fn main() {
    let path = std::env::args().nth(1).unwrap_or_else(|| "/tmp/glass.ppm".into());
    let (w, h, rgba) = glass::nav_panel();
    let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
    for px in rgba.chunks_exact(4) {
        ppm.extend_from_slice(&px[..3]);
    }
    std::fs::write(&path, ppm).expect("запись");
    println!("{path}: {w}x{h}");
}
