//! OCR этикетки ролика: встроенные модели PP-OCRv6 (детектор + кириллический
//! распознаватель) на чистом Rust (tract). Работает в отдельном потоке.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Instant;

use image::{DynamicImage, RgbImage};
use neurocore::label::{parse_label, LabelLine, LabelParse};
use pure_onnx_ocr::{DetLimitType, OcrEngine, OcrEngineBuilder, OcrResult};

const DET_MODEL: &[u8] = include_bytes!("../models/ppocrv6_tiny_det.onnx");
const DET_YAML: &str = include_str!("../models/ppocrv6_tiny_det.yml");
const REC_MODEL: &[u8] = include_bytes!("../models/ppocrv6_tiny_rec_cyrillic.onnx");
const REC_YAML: &str = include_str!("../models/ppocrv6_tiny_rec_cyrillic.yml");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScanSource {
    Camera,
    Photo,
}

#[derive(Clone, Debug)]
pub struct RgbaFrame {
    pub pixels: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug)]
pub struct ScanUpdate {
    pub source: ScanSource,
    pub fields: LabelParse,
    pub preview: Option<RgbaFrame>,
    pub error: Option<String>,
    pub elapsed_ms: u128,
}

pub enum OcrJob {
    Camera { rgb: Vec<u8>, width: u32, height: u32 },
    Photo { path: PathBuf },
}

#[derive(Clone)]
pub struct OcrHandle {
    tx: Sender<OcrJob>,
}

impl OcrHandle {
    pub fn submit_camera(&self, rgb: Vec<u8>, width: u32, height: u32) {
        let _ = self.tx.send(OcrJob::Camera { rgb, width, height });
    }

    pub fn submit_photo(&self, path: PathBuf) {
        let _ = self.tx.send(OcrJob::Photo { path });
    }
}

fn build_engine() -> Result<OcrEngine, String> {
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
        .clamp(1, 4);
    OcrEngineBuilder::new()
        .det_model_bytes(DET_MODEL.to_vec())
        .det_config_yaml(DET_YAML)
        .rec_model_bytes(REC_MODEL.to_vec())
        .rec_config_yaml(REC_YAML)
        .det_limit_side_len(960)
        .det_limit_type(DetLimitType::Max)
        .rec_batch_size(1)
        .inference_threads(threads)
        .build()
        .map_err(|e| format!("Не удалось загрузить OCR-модели: {e}"))
}

/// Превратить результаты OCR в строки этикетки, выровненные по повороту текста.
pub fn results_to_lines(results: &[OcrResult]) -> Vec<LabelLine> {
    // Угол базовой линии текста по рамкам слов (рамка PaddleOCR идёт вдоль строки).
    let mut sum_cos = 0.0f64;
    let mut sum_sin = 0.0f64;
    let mut weight = 0.0f64;
    for r in results {
        let pts = poly_points(r);
        if pts.len() >= 2 {
            let (dx, dy) = (pts[1].0 - pts[0].0, pts[1].1 - pts[0].1);
            let len = (dx * dx + dy * dy).sqrt();
            if len > 1.0 {
                let a = dy.atan2(dx);
                let w = len * (r.text.chars().count().max(1) as f64);
                sum_cos += a.cos() * w;
                sum_sin += a.sin() * w;
                weight += w;
            }
        }
    }
    let (cos, sin) = if weight > 0.0 {
        let a = sum_sin.atan2(sum_cos);
        (a.cos(), a.sin())
    } else {
        (1.0, 0.0)
    };

    let mut lines = Vec::new();
    for r in results {
        let text = r.text.trim();
        if text.is_empty() {
            continue;
        }
        let pts = poly_points(r);
        if pts.is_empty() {
            continue;
        }
        let (mut cx, mut cy) = (0.0, 0.0);
        for (x, y) in &pts {
            cx += *x;
            cy += *y;
        }
        cx /= pts.len() as f64;
        cy /= pts.len() as f64;
        // Поворачиваем центры так, чтобы строки этикетки стали горизонтальными.
        let u = cx * cos + cy * sin;
        let v = -cx * sin + cy * cos;
        lines.push(LabelLine { text: text.to_string(), x: u, y: v });
    }
    lines
}

fn poly_points(r: &OcrResult) -> Vec<(f64, f64)> {
    let mut pts: Vec<(f64, f64)> = r
        .bounding_box
        .exterior()
        .points()
        .map(|p| (p.x(), p.y()))
        .collect();
    if pts.len() > 1 {
        let first = pts[0];
        let last = *pts.last().unwrap();
        if (first.0 - last.0).abs() < 0.01 && (first.1 - last.1).abs() < 0.01 {
            pts.pop();
        }
    }
    pts
}

fn process_camera(engine: &OcrEngine, rgb: Vec<u8>, width: u32, height: u32) -> ScanUpdate {
    let start = Instant::now();
    let result = (|| -> Result<LabelParse, String> {
        let img = RgbImage::from_raw(width, height, rgb)
            .ok_or_else(|| "Буфер кадра неверного размера".to_string())?;
        let dynimg = DynamicImage::ImageRgb8(img);
        let res = engine
            .run_from_image(&dynimg)
            .map_err(|e| format!("OCR: {e}"))?;
        let lines = results_to_lines(&res);
        Ok(parse_label(&lines))
    })();
    ScanUpdate {
        source: ScanSource::Camera,
        fields: result.as_ref().cloned().unwrap_or_default(),
        preview: None,
        error: result.err(),
        elapsed_ms: start.elapsed().as_millis(),
    }
}

fn open_oriented(path: &PathBuf) -> Result<DynamicImage, String> {
    use image::{ImageDecoder, ImageReader};
    let reader = ImageReader::open(path)
        .map_err(|e| format!("Не удалось открыть фото: {e}"))?
        .with_guessed_format()
        .map_err(|e| format!("Не удалось определить формат: {e}"))?;
    let mut decoder = reader
        .into_decoder()
        .map_err(|e| format!("Не удалось декодировать фото: {e}"))?;
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(decoder)
        .map_err(|e| format!("Не удалось декодировать фото: {e}"))?;
    img.apply_orientation(orientation);
    Ok(img)
}

pub fn load_photo_rgb(path: &PathBuf) -> Result<(Vec<u8>, u32, u32), String> {
    let img = open_oriented(path)?;
    let rgb = img.to_rgb8();
    let (w, h) = rgb.dimensions();
    let max_side = 1600u32;
    let scale = (max_side as f32 / w.max(h) as f32).min(1.0);
    if scale < 1.0 {
        let nw = ((w as f32 * scale).round() as u32).max(1);
        let nh = ((h as f32 * scale).round() as u32).max(1);
        let resized = image::imageops::resize(&rgb, nw, nh, image::imageops::FilterType::Triangle);
        Ok((resized.into_raw(), nw, nh))
    } else {
        Ok((rgb.into_raw(), w, h))
    }
}

fn photo_preview(path: &PathBuf) -> Option<RgbaFrame> {
    let img = open_oriented(path).ok()?;
    let max_side = 900u32;
    let (w, h) = (img.width(), img.height());
    let scale = (max_side as f32 / w.max(h) as f32).min(1.0);
    let (nw, nh) = if scale < 1.0 {
        (((w as f32 * scale).round() as u32).max(1), ((h as f32 * scale).round() as u32).max(1))
    } else {
        (w, h)
    };
    let rgba = if scale < 1.0 {
        let small = img.resize_exact(nw, nh, image::imageops::FilterType::Triangle);
        small.to_rgba8()
    } else {
        img.to_rgba8()
    };
    Some(RgbaFrame { pixels: rgba.into_raw(), width: nw, height: nh })
}

fn process_photo(engine: &OcrEngine, path: &PathBuf) -> ScanUpdate {
    let start = Instant::now();
    let preview = photo_preview(path);
    let result = (|| -> Result<LabelParse, String> {
        let (rgb, w, h) = load_photo_rgb(path)?;
        let img = RgbImage::from_raw(w, h, rgb)
            .ok_or_else(|| "Буфер фото неверного размера".to_string())?;
        let dynimg = DynamicImage::ImageRgb8(img);
        let res = engine
            .run_from_image(&dynimg)
            .map_err(|e| format!("OCR: {e}"))?;
        let lines = results_to_lines(&res);
        Ok(parse_label(&lines))
    })();
    ScanUpdate {
        source: ScanSource::Photo,
        fields: result.as_ref().cloned().unwrap_or_default(),
        preview,
        error: result.err(),
        elapsed_ms: start.elapsed().as_millis(),
    }
}

/// Запустить фоновый поток OCR. Движок создаётся лениво при первом кадре.
pub fn spawn_ocr_worker<F>(on_update: F) -> OcrHandle
where
    F: Fn(ScanUpdate) + Send + 'static,
{
    let (tx, rx): (Sender<OcrJob>, Receiver<OcrJob>) = mpsc::channel();
    std::thread::Builder::new()
        .name("ng-ocr".to_string())
        .spawn(move || {
            let mut engine: Option<OcrEngine> = None;
            let mut engine_err: Option<String> = None;
            while let Ok(mut job) = rx.recv() {
                // Забираем только самый свежий кадр, чтобы не копить очередь.
                while let Ok(next) = rx.try_recv() {
                    job = next;
                }
                if engine.is_none() && engine_err.is_none() {
                    match build_engine() {
                        Ok(e) => engine = Some(e),
                        Err(e) => engine_err = Some(e),
                    }
                }
                let Some(eng) = engine.as_ref() else {
                    on_update(ScanUpdate {
                        source: match job {
                            OcrJob::Camera { .. } => ScanSource::Camera,
                            OcrJob::Photo { .. } => ScanSource::Photo,
                        },
                        fields: LabelParse::default(),
                        preview: None,
                        error: engine_err.clone(),
                        elapsed_ms: 0,
                    });
                    continue;
                };
                let update = match job {
                    OcrJob::Camera { rgb, width, height } => process_camera(eng, rgb, width, height),
                    OcrJob::Photo { path } => process_photo(eng, &path),
                };
                on_update(update);
            }
        })
        .expect("spawn OCR worker");
    OcrHandle { tx }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geometry_aligns_rotated_boxes() {
        use pure_onnx_ocr::{Polygon, Point};
        fn boxed(text: &str, cx: f64, cy: f64, angle_deg: f64) -> OcrResult {
            let a = angle_deg.to_radians();
            let (c, s) = (a.cos(), a.sin());
            let half_w = 60.0;
            let half_h = 15.0;
            let corners = [(-half_w, -half_h), (half_w, -half_h), (half_w, half_h), (-half_w, half_h)];
            let pts: Vec<(f64, f64)> = corners
                .iter()
                .map(|(x, y)| (cx + x * c - y * s, cy + x * s + y * c))
                .collect();
            let ring: Vec<Point<f64>> = pts
                .iter()
                .chain(pts.first())
                .map(|(x, y)| Point::new(*x, *y))
                .collect();
            OcrResult {
                text: text.to_string(),
                confidence: 0.99,
                bounding_box: Polygon::new(ring.into(), vec![]),
            }
        }
        // Подпись слева, значение справа, вся строка наклонена на 12 градусов.
        let res = vec![
            boxed("Design Name", 200.0, 190.0, 12.0),
            boxed("2608", 300.0, 211.3, 12.0),
            boxed("Colour Name", 200.0, 290.0, 12.0),
            boxed("14", 300.0, 311.3, 12.0),
        ];
        let lines = results_to_lines(&res);
        let p = parse_label(&lines);
        assert_eq!(p.name, "2608");
        assert_eq!(p.color, "14");
    }
}
