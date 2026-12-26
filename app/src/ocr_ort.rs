//! Инференс OCR на ONNX Runtime.
//!
//! Отличие от `pure-onnx-ocr` только в одном месте: сам прогон моделей.
//! Препроцессинг, постобработка, кропы и CTC-декодер берутся из того же крейта,
//! поэтому разбор полей не меняется по построению. Рантайм выбран по замеру:
//! `docs/CONTEXT.md` §0.5 (детекция ×2,5–4,2, распознавание ×8,7–14,2 к tract).

use std::cell::RefCell;
use std::sync::Arc;

use image::{imageops, DynamicImage, GenericImageView, RgbImage};
use ndarray::{Array2, Array3, Axis};
use geo_types::{Coord, LineString};
use ort::session::Session;
use ort::value::Value;
use pure_onnx_ocr::{
    crop_quad, min_area_quad, ColorOrder, DetLimitType, DetPolygonUnclipper,
    DetPolygonUnclipperConfig, DetPostProcessor, DetPostProcessorConfig, DetPreProcessor,
    DetPreProcessorConfig, OcrResult, PaddleInferenceConfig, RecDictionary, RecInferenceOutput,
    RecPostProcessor, RecPostProcessorConfig, RecPreProcessor, RecPreProcessorConfig,
};

use pure_onnx_ocr::Polygon;

const DET_MODEL: &[u8] = include_bytes!("../models/ppocrv6_tiny_det.onnx");
const DET_YAML: &str = include_str!("../models/ppocrv6_tiny_det.yml");
const REC_MODEL: &[u8] = include_bytes!("../models/ppocrv6_tiny_rec_cyrillic.onnx");
const REC_YAML: &str = include_str!("../models/ppocrv6_tiny_rec_cyrillic.yml");
const DET_LIMIT_SIDE_LEN: u32 = 960;

pub struct OcrOrt {
    det: RefCell<Session>,
    rec: RefCell<Session>,
    det_input: String,
    rec_input: String,
    det_pre: DetPreProcessor,
    det_post: DetPostProcessor,
    unclipper: DetPolygonUnclipper,
    rec_pre: RecPreProcessor,
    rec_post: RecPostProcessor,
}

impl OcrOrt {
    pub fn build(threads: usize) -> Result<Self, String> {
        let det_cfg = PaddleInferenceConfig::from_yaml_str(DET_YAML)
            .map_err(|e| format!("конфиг детектора: {e}"))?;
        let rec_cfg = PaddleInferenceConfig::from_yaml_str(REC_YAML)
            .map_err(|e| format!("конфиг распознавателя: {e}"))?;

        let mut det_pre_cfg = DetPreProcessorConfig {
            limit_side_len: DET_LIMIT_SIDE_LEN,
            limit_type: DetLimitType::Max,
            color_order: det_cfg.color_order.unwrap_or(ColorOrder::Bgr),
            ..DetPreProcessorConfig::default()
        };
        if let Some(mean) = det_cfg.normalize_mean {
            det_pre_cfg.mean = mean;
        }
        if let Some(std) = det_cfg.normalize_std {
            det_pre_cfg.std = std;
        }

        // Постобработка детектора берётся из дефолтов крейта, а не из YAML:
        // движок на tract работает именно с ними (`det_postprocess_from_model_config`
        // выключен), и сверка движков требует одинаковых порогов.
        let det_post_cfg = DetPostProcessorConfig::default();
        let unclip_cfg = DetPolygonUnclipperConfig::default();

        let mut rec_pre_cfg = RecPreProcessorConfig {
            color_order: rec_cfg.color_order.unwrap_or(ColorOrder::Bgr),
            ..RecPreProcessorConfig::default()
        };
        if let Some(shape) = rec_cfg.rec_image_shape {
            rec_pre_cfg.target_height = shape[1];
            rec_pre_cfg.max_width = shape[2];
        }

        let dictionary = RecDictionary::from_inference_yml_str(REC_YAML)
            .map_err(|e| format!("словарь распознавателя: {e}"))?;
        let dictionary = Arc::new(dictionary);
        let rec_post_cfg = RecPostProcessorConfig {
            blank_id: dictionary.blank_id(),
            ..RecPostProcessorConfig::default()
        };

        let env = environment()?;
        let session = |bytes: &[u8]| -> Result<Session, String> {
            let err = |e: ort::Error| format!("ONNX Runtime: {e}");
            let builder = Session::builder(env).map_err(err)?;
            let builder = builder
                .with_optimization_level(ort::session::builder::GraphOptimizationLevel::All)
                .map_err(|e| err(e.into()))?;
            let mut builder = builder.with_intra_threads(threads).map_err(|e| err(e.into()))?;
            builder.commit_from_memory(bytes).map_err(|e| err(e.into()))
        };
        let det = session(DET_MODEL)?;
        let rec = session(REC_MODEL)?;
        let det_input = det.inputs()[0].name().to_string();
        let rec_input = rec.inputs()[0].name().to_string();

        Ok(Self {
            det: RefCell::new(det),
            rec: RefCell::new(rec),
            det_input,
            rec_input,
            det_pre: DetPreProcessor::new(det_pre_cfg),
            det_post: DetPostProcessor::new(det_post_cfg),
            unclipper: DetPolygonUnclipper::new(unclip_cfg),
            rec_pre: RecPreProcessor::new(rec_pre_cfg),
            rec_post: RecPostProcessor::new(dictionary, rec_post_cfg),
        })
    }

    pub fn run_from_image(&self, image: &DynamicImage) -> Result<Vec<OcrResult>, String> {
        let polygons = self.detect(image)?;
        if polygons.is_empty() {
            return Ok(Vec::new());
        }
        let rgb = image.to_rgb8();
        let dims = image.dimensions();
        polygons
            .into_iter()
            .map(|polygon| {
                let crop = crop_polygon(&rgb, &polygon, dims);
                let sequence = self.recognize(&crop)?;
                Ok(OcrResult {
                    text: sequence.text,
                    confidence: sequence.confidence,
                    bounding_box: polygon,
                })
            })
            .collect()
    }

    fn detect(&self, image: &DynamicImage) -> Result<Vec<Polygon<f64>>, String> {
        let pre = self.det_pre.process(image).map_err(|e| format!("детектор: {e}"))?;
        let map = self.run_det(&pre)?;
        let boxes = self.det_post.db_boxes(&map, &self.unclipper)
            .map_err(|e| format!("детектор: {e}"))?;
        let (scale_x, scale_y) = pre.inverse_scale();
        let (width, height) = (image.width() as f64, image.height() as f64);
        Ok(boxes
            .into_iter()
            .map(|b| {
                let mut coords: Vec<Coord<f64>> = b
                    .quad
                    .iter()
                    .map(|&(x, y)| Coord {
                        x: (x * scale_x).round().clamp(0.0, width),
                        y: (y * scale_y).round().clamp(0.0, height),
                    })
                    .collect();
                coords.push(coords[0]);
                Polygon::new(LineString::from(coords), vec![])
            })
            .collect())
    }

    fn run_det(&self, pre: &pure_onnx_ocr::PreprocessedDetInput) -> Result<Array2<f32>, String> {
        let value = {
            let view = pre.tensor.to_plain_array_view::<f32>()
                .map_err(|e| format!("вход детектора: {e}"))?;
            let shape: Vec<usize> = view.shape().to_vec();
            let data: Vec<f32> = view.iter().copied().collect();
            Value::from_array((shape, data)).map_err(|e| format!("вход детектора: {e}"))?
        };
        let name = self.det_input.clone();
        let mut session = self.det.borrow_mut();
        let outputs = session
            .run(ort::inputs![name.as_str() => value])
            .map_err(|e| format!("детектор: {e}"))?;
        let out = outputs[0].try_extract_array::<f32>()
            .map_err(|e| format!("детектор: {e}"))?;
        let shape = out.shape();
        if shape.len() != 4 || shape[2] == 0 || shape[3] == 0 {
            return Err(format!("детектор: неожиданная форма выхода {shape:?}"));
        }
        Ok(out
            .to_owned()
            .into_dimensionality::<ndarray::Ix4>()
            .map_err(|e| format!("детектор: {e}"))?
            .index_axis(Axis(0), 0)
            .index_axis(Axis(0), 0)
            .to_owned())
    }

    fn recognize(&self, crop: &RgbImage) -> Result<pure_onnx_ocr::DecodedSequence, String> {
        let batch = self.rec_pre.process_images(std::slice::from_ref(crop))
            .map_err(|e| format!("распознаватель: {e}"))?;
        let value = {
            let view = batch.tensor.to_plain_array_view::<f32>()
                .map_err(|e| format!("вход распознавателя: {e}"))?;
            let shape: Vec<usize> = view.shape().to_vec();
            let data: Vec<f32> = view.iter().copied().collect();
            Value::from_array((shape, data)).map_err(|e| format!("вход распознавателя: {e}"))?
        };
        let name = self.rec_input.clone();
        let mut session = self.rec.borrow_mut();
        let outputs = session
            .run(ort::inputs![name.as_str() => value])
            .map_err(|e| format!("распознаватель: {e}"))?;
        let logits: Array3<f32> = outputs[0]
            .try_extract_array::<f32>()
            .map_err(|e| format!("распознаватель: {e}"))?
            .to_owned()
            .into_dimensionality::<ndarray::Ix3>()
            .map_err(|e| format!("распознаватель: {e}"))?;
        let time_steps = logits.shape()[1];
        let scale = if batch.max_width > 0 {
            time_steps as f32 / batch.max_width as f32
        } else {
            0.0
        };
        let valid_timesteps = batch
            .valid_widths
            .iter()
            .map(|w| {
                let steps = if scale > 0.0 {
                    (scale * *w as f32).round() as usize
                } else {
                    time_steps
                };
                steps.clamp(1, time_steps)
            })
            .collect();
        let output = RecInferenceOutput {
            logits,
            valid_timesteps,
        };
        let mut decoded = self.rec_post.process(&output)
            .map_err(|e| format!("распознаватель: {e}"))?;
        decoded
            .pop()
            .ok_or_else(|| "распознаватель: пустой результат".to_string())
    }
}

/// ONNX Runtime разрешает один Environment на процесс: экземпляр общий.
fn environment() -> Result<&'static ort::environment::Environment, String> {
    static ENV: std::sync::OnceLock<ort::environment::Environment> = std::sync::OnceLock::new();
    if let Some(env) = ENV.get() {
        return Ok(env);
    }
    let name = "neurogruzchik-ocr";
    let env = match ort::init().with_name(name).build() {
        Ok(env) => env,
        Err(first) => {
            // В APK библиотека лежит в lib/arm64-v8a рядом с нашим модулем;
            // на части прошивок её нет в пути поиска загрузчика, поэтому путь
            // берём из карты памяти собственного процесса.
            let path = own_writable_lib_path()
                .ok_or_else(|| format!("ONNX Runtime: {first}"))?;
            ort::init_from(path)
                .map_err(|e| format!("ONNX Runtime: {e}"))?
                .with_name(name)
                .build()
                .map_err(|e| format!("ONNX Runtime: {e}"))?
        }
    };
    let _ = ENV.set(env);
    Ok(ENV.get().expect("окружение только что установлено"))
}

fn own_writable_lib_path() -> Option<std::path::PathBuf> {
    let maps = std::fs::read_to_string("/proc/self/maps").ok()?;
    own_lib_from_maps(&maps)
}

/// Путь к соседней `libonnxruntime.so` по карте памяти процесса: ищем наш модуль.
fn own_lib_from_maps(maps: &str) -> Option<std::path::PathBuf> {
    for line in maps.lines() {
        let path = line.split_whitespace().nth(5)?;
        if !path.contains("neurogruzchik") || !path.ends_with(".so") {
            continue;
        }
        let dir = std::path::Path::new(path).parent()?;
        let candidate = dir.join("libonnxruntime.so");
        if candidate.exists() {
            return Some(candidate);
        }
    }
    None
}

fn crop_polygon(rgb: &RgbImage, polygon: &Polygon<f64>, dims: (u32, u32)) -> RgbImage {
    if let Some(crop) = min_area_quad(polygon).and_then(|quad| crop_quad(rgb, &quad)) {
        return crop;
    }
    let (x0, y0, x1, y1) = polygon_bounds(polygon, dims);
    imageops::crop_imm(rgb, x0, y0, x1 - x0, y1 - y0).to_image()
}

fn polygon_bounds(polygon: &Polygon<f64>, dims: (u32, u32)) -> (u32, u32, u32, u32) {
    let (w, h) = (dims.0 as f64, dims.1 as f64);
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for c in polygon.exterior().coords() {
        x0 = x0.min(c.x);
        y0 = y0.min(c.y);
        x1 = x1.max(c.x);
        y1 = y1.max(c.y);
    }
    let clamp = |v: f64, max: f64| v.clamp(0.0, max) as u32;
    let (x0, y0) = (clamp(x0, w), clamp(y0, h));
    let (x1, y1) = (clamp(x1, w).max(x0 + 1).min(dims.0), clamp(y1, h).max(y0 + 1).min(dims.1));
    (x0, y0, x1, y1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Rgb};
    use pure_onnx_ocr::{DetLimitType, OcrEngineBuilder};

    /// Синтетическая «этикетка»: четыре строки штрихов вместо букв.
    /// Шрифта в репозитории нет, детектору и CTC-декодеру форм достаточно.
    fn label_image() -> DynamicImage {
        let mut img = ImageBuffer::from_pixel(900, 320, Rgb([255u8, 255, 255]));
        for line in 0..4u32 {
            let y = 40 + line * 70;
            for letter in 0..8u32 {
                let x = 60 + letter * 90;
                for dx in 0..14u32 {
                    for dy in 0..44u32 {
                        img.put_pixel(x + dx, y + dy, Rgb([20u8, 20, 20]));
                    }
                }
                if letter % 2 == 0 {
                    for dx in 0..40u32 {
                        for dy in 0..10u32 {
                            img.put_pixel(x + dx, y + 18 + dy, Rgb([20u8, 20, 20]));
                        }
                    }
                }
            }
        }
        DynamicImage::ImageRgb8(img)
    }

    fn tract_engine() -> pure_onnx_ocr::OcrEngine {
        OcrEngineBuilder::new()
            .det_model_bytes(DET_MODEL.to_vec())
            .det_config_yaml(DET_YAML)
            .rec_model_bytes(REC_MODEL.to_vec())
            .rec_config_yaml(REC_YAML)
            .det_limit_side_len(DET_LIMIT_SIDE_LEN)
            .det_limit_type(DetLimitType::Max)
            .rec_batch_size(1)
            .inference_threads(1)
            .build()
            .expect("tract-движок собирается")
    }

    fn ort_available() -> bool {
        if std::env::var_os("ORT_DYLIB_PATH").is_some() {
            return true;
        }
        eprintln!("ORT_DYLIB_PATH не задан: сравнение движков пропущено");
        false
    }

    #[test]
    fn own_lib_from_maps_finds_neighbour() {
        let maps = "7f00-7f01 r-xp 00000000 fd:01 123 /data/app/x/lib/arm64/libneurogruzchik.so\n";
        // Каталог не существует — путь не принимается.
        assert!(own_lib_from_maps(maps).is_none());

        let dir = std::env::temp_dir().join("neurogruzchik-ort-maps");
        std::fs::create_dir_all(&dir).expect("каталог");
        let own = dir.join("libneurogruzchik.so");
        std::fs::write(&own, b"x").expect("файл");
        std::fs::write(dir.join("libonnxruntime.so"), b"y").expect("сосед");
        let line = format!(
            "7f00-7f01 r-xp 00000000 fd:01 123 {}\n",
            own.display()
        );
        assert_eq!(
            own_lib_from_maps(&line),
            Some(dir.join("libonnxruntime.so"))
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn engine_parity_with_tract() {
        if !ort_available() {
            return;
        }
        let img = label_image();
        // Числовая сверка: один и тот же вход, два рантайма.
        {
            use pure_onnx_ocr::{DetInferenceSession, DetPreProcessor, DetPreProcessorConfig};
            let pre = DetPreProcessor::new(DetPreProcessorConfig::default())
                .process(&img).expect("препроцессинг");
            let map_tract = DetInferenceSession::from_bytes(DET_MODEL)
                .expect("tract-сессия")
                .run(&pre).expect("tract прогон").probability_map;
            let ort_engine = OcrOrt::build(1).expect("ORT");
            let map_ort = {
                // тот же путь, что в detect(): переиспользуем публичный метод через временный вызов
                let mut m: Option<Array2<f32>> = None;
                let pre2 = DetPreProcessor::new(DetPreProcessorConfig::default())
                    .process(&img).expect("препроцессинг");
                m = Some(ort_engine.run_det(&pre2).expect("ORT прогон"));
                m.unwrap()
            };
            let diff = map_tract
                .iter()
                .zip(map_ort.iter())
                .map(|(a, b)| (a - b).abs())
                .fold(0.0f32, f32::max);
            let above = |m: &Array2<f32>| m.iter().filter(|v| **v > 0.2).count();
            eprintln!(
                "карта детектора: tract max {:.3} выше 0.2 {} / ORT max {:.3} выше 0.2 {}; max|Δ| {:.6}",
                map_tract.iter().fold(0.0f32, |a, b| a.max(*b)), above(&map_tract),
                map_ort.iter().fold(0.0f32, |a, b| a.max(*b)), above(&map_ort),
                diff
            );
            assert!(diff < 1e-3, "карты детектора расходятся: max|Δ| {diff}");
        }
        let tract = tract_engine().run_from_image(&img).expect("tract распознал");
        let ort = OcrOrt::build(1)
            .expect("ORT-движок собирается")
            .run_from_image(&img)
            .expect("ORT распознал");

        assert_eq!(
            tract.len(),
            ort.len(),
            "число найденных строк: tract {} / ORT {}",
            tract.len(),
            ort.len()
        );
        for (i, (a, b)) in tract.iter().zip(ort.iter()).enumerate() {
            assert_eq!(
                a.text, b.text,
                "текст строки {i}: tract {:?} / ORT {:?}",
                a.text, b.text
            );
            assert!(
                (a.confidence - b.confidence).abs() < 0.05,
                "уверенность строки {i}: tract {} / ORT {}",
                a.confidence,
                b.confidence
            );
            for (ca, cb) in a
                .bounding_box
                .exterior()
                .coords()
                .zip(b.bounding_box.exterior().coords())
            {
                assert!(
                    (ca.x - cb.x).abs() <= 2.0 && (ca.y - cb.y).abs() <= 2.0,
                    "рамка строки {i}: {:?} против {:?}",
                    (ca.x, ca.y),
                    (cb.x, cb.y)
                );
            }
        }
    }
}
