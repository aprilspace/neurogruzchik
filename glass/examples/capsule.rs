fn main() {
    let path = std::env::args().nth(1).unwrap_or_else(|| "/tmp/dock.rgba".into());
    let (w, h, rgba) = glass::dock_panel();
    std::fs::write(&path, &rgba).expect("запись");
    println!("{path}: {w}x{h} rgba");
}
