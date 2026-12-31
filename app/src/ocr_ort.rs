//! Инференс OCR на ONNX Runtime.
//!
//! Отличие от `pure-onnx-ocr` только в одном месте: сам прогон моделей.
//! Препроцессинг, постобработка, кропы и CTC-декодер берутся из того же крейта,
//! поэтому разбор полей не меняется по построению. Рантайм выбран по замеру:
//! `docs/CONTEXT.md` §0.5 (детекция 85,6 → 27,5 мс, полный конвейер 29,2 → 14,3 мс).

use std::cell::RefCell;
use std::sync::Arc;

use image::{imageops, DynamicImage, GenericImageView, RgbImage};
use ndarray::{Array2, Array3, Axis};
use geo_types::{Coord, LineString};
use ort::session::Session;
use ort::value::{TensorRef, Value};
use crate::ocr_port::crop::{crop_quad, min_area_quad};
use crate::ocr_port::paddle_config::{ColorOrder, PaddleInferenceConfig};
use crate::ocr_port::postprocessing::{
    DetPolygonUnclipper, DetPolygonUnclipperConfig, DetPostProcessor, DetPostProcessorConfig,
};
use crate::ocr_port::preprocessing::{
    DetLimitType, DetPreProcessor, DetPreProcessorConfig, PreprocessedDetInput,
};
use crate::ocr_port::recognition::{
    RecInferenceOutput, RecPostProcessor, RecPostProcessorConfig,
};
use crate::ocr_port::dictionary::RecDictionary;
use crate::ocr_port::preprocessing::{RecPreProcessor, RecPreProcessorConfig};
use crate::ocr_port::ctc::DecodedSequence;
use crate::ocr_port::engine::OcrResult;
use geo_types::Polygon;

const DET_MODEL: &[u8] = include_bytes!("../models/ppocrv6_small_det.onnx");
const DET_YAML: &str = include_str!("../models/ppocrv6_small_det.yml");
const REC_MODEL: &[u8] = include_bytes!("../models/ppocrv6_small_rec_cyrillic.onnx");
const REC_YAML: &str = include_str!("../models/ppocrv6_small_rec_cyrillic.yml");
/// Детекция идёт на уменьшенной стороне: 640 вместо 960 даёт 2,25× меньше
/// операций. Если детектор не нашёл ни одной рамки, кадр повторяется в 960
/// (этап A, A25).
const DET_LIMIT_SIDE_LEN: u32 = 640;
const DET_LIMIT_SIDE_LEN_HIRES: u32 = 960;

pub struct OcrOrt {
    det: RefCell<Session>,
    rec: RefCell<Session>,
    det_input: String,
    rec_input: String,
    det_pre: DetPreProcessor,
    /// Конфиг детектора для повторного прохода в полном разрешении (A25).
    det_cfg: DetPreProcessorConfig,
    det_pre_hi: RefCell<Option<DetPreProcessor>>,
    det_post: DetPostProcessor,
    unclipper: DetPolygonUnclipper,
    rec_pre: RecPreProcessor,
    rec_post: RecPostProcessor,
}

/// Пороги детектора из `inference.yml` модели, с дефолтами крейта как запасными.
/// У small-детектора `box_thresh` 0,45 против дефолтных 0,6: со старыми порогами
/// слова с оценкой 0,45–0,6 терялись бы.
fn det_configs(
    cfg: &PaddleInferenceConfig,
) -> (DetPostProcessorConfig, DetPolygonUnclipperConfig) {
    let mut post = DetPostProcessorConfig::default();
    if let Some(v) = cfg.det_thresh {
        post.threshold = v;
    }
    if let Some(v) = cfg.det_box_thresh {
        post.box_threshold = v;
    }
    if let Some(v) = cfg.det_max_candidates {
        post.max_candidates = v;
    }
    let mut unclip = DetPolygonUnclipperConfig::default();
    if let Some(v) = cfg.det_unclip_ratio {
        unclip.unclip_ratio = v;
    }
    (post, unclip)
}

impl OcrOrt {
    pub fn build(det_threads: usize, rec_threads: usize) -> Result<Self, String> {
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

        let (det_post_cfg, unclip_cfg) = det_configs(&det_cfg);

        let mut rec_pre_cfg = RecPreProcessorConfig {
            color_order: rec_cfg.color_order.unwrap_or(ColorOrder::Bgr),
            ..RecPreProcessorConfig::default()
        };
        if let Some(shape) = rec_cfg.rec_image_shape {
            rec_pre_cfg.target_height = shape[1];
            // Ширину полотна берём из модели без самодеятельности: полотно 320 вместо
            // 640 уже меняет распознанный текст (сверка движков до A0.4), а проверять
            // такую замену нечем — реальных фото этикеток у агента нет (§0.13, долг).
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
        let session = |bytes: &[u8], threads: usize| -> Result<Session, String> {
            let err = |e: ort::Error| format!("ONNX Runtime: {e}");
            let builder = Session::builder(env).map_err(err)?;
            let builder = builder
                .with_optimization_level(ort::session::builder::GraphOptimizationLevel::All)
                .map_err(|e| err(e.into()))?;
            let mut builder = builder.with_intra_threads(threads).map_err(|e| err(e.into()))?;
            builder.commit_from_memory(bytes).map_err(|e| err(e.into()))
        };
        // Детектор делает в разы больше работы — ему все большие ядра; у распознавателя
        // мелкие GEMM, параллель почти не окупается (этап A, A29).
        let det = session(DET_MODEL, det_threads)?;
        let rec = session(REC_MODEL, rec_threads)?;
        let det_input = det.inputs()[0].name().to_string();
        let rec_input = rec.inputs()[0].name().to_string();

        Ok(Self {
            det: RefCell::new(det),
            rec: RefCell::new(rec),
            det_input,
            rec_input,
            det_pre: DetPreProcessor::new(det_pre_cfg),
            det_cfg: det_pre_cfg,
            det_pre_hi: RefCell::new(None),
            det_post: DetPostProcessor::new(det_post_cfg),
            unclipper: DetPolygonUnclipper::new(unclip_cfg),
            rec_pre: RecPreProcessor::new(rec_pre_cfg),
            rec_post: RecPostProcessor::new(dictionary, rec_post_cfg),
        })
    }

    /// Холостой прогон на синтетическом кадре: арены ORT и веса разогреваются
    /// до того, как человек навёл камеру (этап A, A14). Результат не нужен.
    pub fn warm_up(&self) {
        let mut img = RgbImage::new(320, 96);
        for (x, y, p) in img.enumerate_pixels_mut() {
            let v = if ((x / 8) + (y / 8)) % 3 == 0 { 40 } else { 220 };
            *p = image::Rgb([v, v, v]);
        }
        let frame = DynamicImage::ImageRgb8(img);
        let _ = self.detect(&frame);
        let _ = self.run_from_image(&frame);
    }

    pub fn run_from_image(&self, image: &DynamicImage) -> Result<Vec<OcrResult>, String> {
        let polygons = self.detect(image)?;
        if polygons.is_empty() {
            return Ok(Vec::new());
        }
        self.recognize_polygons(image, polygons)
    }

    /// Распознавание по готовым рамкам: детекция не повторяется. Нужно, когда кадр
    /// выпрямляют по наклону — рамки уже есть, платить за детектор второй раз незачем.
    pub fn recognize_polygons(
        &self,
        image: &DynamicImage,
        polygons: Vec<Polygon<f64>>,
    ) -> Result<Vec<OcrResult>, String> {
        self.recognize_crops(image, polygons, 0.0)
    }

    /// Распознавание с выпрямлением: кропы слов поворачиваются на `-skew_deg`
    /// вокруг своих центров вместо поворота всего кадра (docs/CONTEXT.md §0.11).
    pub fn recognize_polygons_deskewed(
        &self,
        image: &DynamicImage,
        polygons: Vec<Polygon<f64>>,
        skew_deg: f64,
    ) -> Result<Vec<OcrResult>, String> {
        self.recognize_crops(image, polygons, skew_deg)
    }

    fn recognize_crops(
        &self,
        image: &DynamicImage,
        polygons: Vec<Polygon<f64>>,
        skew_deg: f64,
    ) -> Result<Vec<OcrResult>, String> {
        // Кадр почти всегда уже RGB: копия 2,7 МБ на каждый вызов (2-3 мс) не нужна.
        let owned;
        let rgb = match image.as_rgb8() {
            Some(r) => r,
            None => {
                owned = image.to_rgb8();
                &owned
            }
        };
        let dims = image.dimensions();
        polygons
            .into_iter()
            .map(|polygon| {
                let crop = deskew_crop(crop_polygon(rgb, &polygon, dims), skew_deg);
                let sequence = self.recognize(&crop)?;
                Ok(OcrResult {
                    text: sequence.text,
                    confidence: sequence.confidence,
                    bounding_box: polygon,
                })
            })
            .collect()
    }

    /// Рамки текста на кадре (без распознавания).
    pub fn detect_polygons(&self, image: &DynamicImage) -> Result<Vec<Polygon<f64>>, String> {
        self.detect(image)
    }

    fn detect(&self, image: &DynamicImage) -> Result<Vec<Polygon<f64>>, String> {
        let boxes = self.detect_with(&self.det_pre, image)?;
        if !boxes.is_empty() {
            return Ok(boxes);
        }
        // Ничего не нашли на уменьшенной стороне — пробуем полное разрешение.
        if self.det_cfg.limit_side_len >= DET_LIMIT_SIDE_LEN_HIRES {
            return Ok(boxes);
        }
        if self.det_pre_hi.borrow().is_none() {
            let mut cfg = self.det_cfg;
            cfg.limit_side_len = DET_LIMIT_SIDE_LEN_HIRES;
            *self.det_pre_hi.borrow_mut() = Some(DetPreProcessor::new(cfg));
        }
        let hi = self.det_pre_hi.borrow();
        let pre = hi.as_ref().expect("препроцессор 960");
        self.detect_with(pre, image)
    }

    fn detect_with(
        &self,
        det_pre: &DetPreProcessor,
        image: &DynamicImage,
    ) -> Result<Vec<Polygon<f64>>, String> {
        let pre = det_pre.process(image).map_err(|e| format!("детектор: {e}"))?;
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

    fn run_det(&self, pre: &PreprocessedDetInput) -> Result<Array2<f32>, String> {
        // Препроцессор отдаёт ndarray, поэтому вид берём напрямую, без обёртки tract.
        let view = pre.tensor.view();
        let shape: Vec<usize> = view.shape().to_vec();
        let name = self.det_input.clone();
        let mut session = self.det.borrow_mut();
        // Вход отдаём без копии: тензор препроцессора contiguous (6,3 МБ на кадр).
        let outputs = match view.as_slice() {
            Some(data) => session.run(ort::inputs![
                name.as_str() => TensorRef::from_array_view((shape, data))
                    .map_err(|e| format!("вход детектора: {e}"))?
            ]),
            None => session.run(ort::inputs![
                name.as_str() => Value::from_array((shape, view.iter().copied().collect::<Vec<f32>>()))
                    .map_err(|e| format!("вход детектора: {e}"))?
            ]),
        }
        .map_err(|e| format!("детектор: {e}"))?;
        let out = outputs[0]
            .try_extract_array::<f32>()
            .map_err(|e| format!("детектор: {e}"))?;
        let shape = out.shape();
        if shape.len() != 4 || shape[2] == 0 || shape[3] == 0 {
            return Err(format!("детектор: неожиданная форма выхода {shape:?}"));
        }
        // Одна копия: сразу снимаем первые две оси.
        out.index_axis(Axis(0), 0)
            .index_axis(Axis(0), 0)
            .to_owned()
            .into_dimensionality::<ndarray::Ix2>()
            .map_err(|e| format!("детектор: {e}"))
    }

    fn recognize(&self, crop: &RgbImage) -> Result<DecodedSequence, String> {
        let mut all = self.recognize_many(std::slice::from_ref(crop))?;
        all.pop()
            .ok_or_else(|| "распознаватель: пустой результат".to_string())
    }

    /// Распознавание пачки кропов одним прогоном (docs/CONTEXT.md §0.13): кропы
    /// дополняются до общей ширины препроцессором, результат — по одному на кроп
    /// в исходном порядке.
    fn recognize_many(
        &self,
        crops: &[RgbImage],
    ) -> Result<Vec<DecodedSequence>, String> {
        if crops.is_empty() {
            return Ok(Vec::new());
        }
        let batch = self.rec_pre.process_images(crops)
            .map_err(|e| format!("распознаватель: {e}"))?;
        let view = batch.tensor.view();
        let shape: Vec<usize> = view.shape().to_vec();
        let name = self.rec_input.clone();
        let mut session = self.rec.borrow_mut();
        let outputs = match view.as_slice() {
            Some(data) => session.run(ort::inputs![
                name.as_str() => TensorRef::from_array_view((shape, data))
                    .map_err(|e| format!("вход распознавателя: {e}"))?
            ]),
            None => session.run(ort::inputs![
                name.as_str() => Value::from_array((shape, view.iter().copied().collect::<Vec<f32>>()))
                    .map_err(|e| format!("вход распознавателя: {e}"))?
            ]),
        }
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
        self.rec_post.process(&output)
            .map_err(|e| format!("распознаватель: {e}"))
    }
}

/// ONNX Runtime разрешает один Environment на процесс: экземпляр общий.
///
/// Библиотеку грузим сами и заранее: `ort` с `load-dynamic` при неудачном
/// автопоиске паникует (`setup_api` → `panic!`), поэтому полагаться на его
/// автопоиск нельзя — путь должен быть найден до первого обращения к ORT.
fn environment() -> Result<&'static ort::environment::Environment, String> {
    static ENV: std::sync::OnceLock<ort::environment::Environment> = std::sync::OnceLock::new();
    if let Some(env) = ENV.get() {
        return Ok(env);
    }
    let name = "neurogruzchik-ocr";
    let candidates = library_candidates();
    // `.is_file()`, а не `.exists()`: каталог с именем библиотеки не должен
    // считаться найденной библиотекой.
    let builder = match candidates.iter().find(|p| p.is_file()) {
        Some(path) => ort::init_from(path)
            .map_err(|e| format!("ONNX Runtime: {} ({e})", path.display()))?,
        // Последняя попытка — системный поиск самого ORT (dlopen по имени): покрывает
        // случаи, когда библиотека уже загружена процессом или лежит в каталоге из
        // LD_LIBRARY_PATH. `ort::init()` возвращает билдер без Result и паникует при
        // неудаче, поэтому панику ловим здесь и превращаем в сообщение с путями.
        None => {
            let tried: Vec<String> = candidates.iter().map(|p| p.display().to_string()).collect();
            let list = tried.join(", ");
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ort::init())) {
                Ok(builder) => builder,
                Err(_) => {
                    return Err(format!(
                        "нет библиотеки ONNX Runtime; проверены пути: {list}; системный поиск не нашёл"
                    ))
                }
            }
        }
    };
    let env = builder.with_name(name).build()
        .map_err(|e| format!("ONNX Runtime: {e}"))?;
    let _ = ENV.set(env);
    Ok(ENV.get().expect("окружение только что установлено"))
}

/// Где искать `libonnxruntime.so`: переменная окружения, затем каталог нашего
/// APK-модуля (в APK это `nativeLibraryDir`), затем стандартные каталоги Android.
fn library_candidates() -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    if let Some(from_env) = std::env::var_os("ORT_DYLIB_PATH") {
        out.push(std::path::PathBuf::from(from_env));
    }
    if let Some(dir) = own_library_dir() {
        out.push(dir.join("libonnxruntime.so"));
    }
    for dir in ["/system/lib64", "/vendor/lib64", "/data/local/tmp"] {
        out.push(std::path::Path::new(dir).join("libonnxruntime.so"));
    }
    out
}

fn own_library_dir() -> Option<std::path::PathBuf> {
    let maps = std::fs::read_to_string("/proc/self/maps").ok()?;
    own_lib_dir_from_maps(&maps)
}

/// Каталог нашего модуля по карте памяти процесса: в APK рядом с ним лежит
/// `libonnxruntime.so`. Строки без имени файла (анонимные маппинги) пропускаем,
/// путь берём целиком (может содержать пробелы).
fn own_lib_dir_from_maps(maps: &str) -> Option<std::path::PathBuf> {
    for line in maps.lines() {
        let Some((_, path)) = line.split_once(" /") else {
            continue;
        };
        let path = format!("/{path}");
        if !path.contains("neurogruzchik") || !path.ends_with(".so") {
            continue;
        }
        if let Some(dir) = std::path::Path::new(&path).parent() {
            return Some(dir.to_path_buf());
        }
    }
    None
}

// Наклон последнего кропа: `thread_local`, чтобы параллельные тесты не перетирали
// значение друг друга (Nit раунда 9). Вне тестов не существует.
#[cfg(test)]
thread_local! {
    pub(crate) static LAST_CROP_SKEW: std::cell::Cell<f64> = const { std::cell::Cell::new(f64::NAN) };
}

/// Выпрямление кропа слова: наклон кадра `skew_deg` снимается поворотом на `-skew_deg`.
/// Знак задан здесь один раз — тест `deskew_crop_straightens_rows` вызывает именно
/// эту функцию, поэтому перепутанный знак в проде его роняет (QA раунд 6, Major №1).
fn deskew_crop(crop: RgbImage, skew_deg: f64) -> RgbImage {
    #[cfg(test)]
    LAST_CROP_SKEW.with(|v| v.set(skew_deg));
    if skew_deg == 0.0 {
        return crop;
    }
    match crate::ocr::rotate_arbitrary(&DynamicImage::ImageRgb8(crop), -skew_deg) {
        DynamicImage::ImageRgb8(rotated) => rotated,
        other => other.to_rgb8(),
    }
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
    #[test]
    fn models_are_small_cyrillic() {
        assert!(
            super::DET_MODEL.len() > 8_000_000,
            "детектор не small: {} байт",
            super::DET_MODEL.len()
        );
        assert!(
            super::REC_MODEL.len() > 10_000_000,
            "распознаватель не small: {} байт",
            super::REC_MODEL.len()
        );
        assert!(
            super::DET_YAML.contains("PP-OCRv6_small_det"),
            "yml детектора не от small"
        );
        assert!(
            super::REC_YAML.contains("PP-OCRv6_small_rec"),
            "yml распознавателя не от small"
        );
        for ch in ["Ж", "Щ", "Я", "ё"] {
            assert!(
                super::REC_YAML.contains(ch),
                "в словаре распознавателя нет кириллицы: {ch}"
            );
        }
    }

    /// QA 0.11.0, Major M1: модель выдаёт 852 класса (blank + 850 символов + пробел),
    /// словарь без `use_space_char` давал 851 и каждый пробел декодировался как `[UNK]`.
    #[test]
    fn recognition_dictionary_matches_model_classes() {
        let dictionary = RecDictionary::from_inference_yml_str(super::REC_YAML)
            .expect("словарь из yml распознавателя");
        assert_eq!(
            dictionary.len(),
            852,
            "словарь должен покрывать 852 класса модели (blank + 850 + пробел)"
        );
        assert_eq!(dictionary.token(851), Some(" "), "последний класс — пробел");
        assert_eq!(dictionary.blank_id(), 0);
        for ch in ["Ж", "Щ", "Я", "ё"] {
            assert!(
                dictionary.index_of(ch).is_some(),
                "в словаре нет кириллицы: {ch}"
            );
        }
    }

    /// QA 0.11.0, Major M2: пороги детектора должны приходить из yml модели.
    #[test]
    fn detector_thresholds_come_from_yml() {
        let cfg = PaddleInferenceConfig::from_yaml_str(super::DET_YAML).expect("yml детектора");
        let (post, unclip) = super::det_configs(&cfg);
        assert_eq!(post.box_threshold, 0.45, "box_thresh из yml small-детектора");
        assert_eq!(post.threshold, 0.2, "thresh из yml small-детектора");
        assert_eq!(post.max_candidates, 3000, "max_candidates из yml");
        assert_eq!(unclip.unclip_ratio, 1.4, "unclip_ratio из yml");
    }

    use super::*;

    /// QA раунд 6, Major №1: знак выпрямления должен проверяться на прод-функции,
    /// а не на копии формулы в тесте. Наклон меряем по вторым моментам тёмных
    /// пикселей: у наклонённой метки |угол| > 4°, после выпрямления — вдвое меньше.
    #[test]
    fn deskew_crop_straightens_rows() {
        use image::{Rgb, RgbImage};
        let mut rgb = RgbImage::from_pixel(400, 240, Rgb([255, 255, 255]));
        for y in 100..130 {
            for x in 100..320 {
                rgb.put_pixel(x, y, Rgb([20, 20, 20]));
            }
        }
        let skew = 8.0f64;
        let tilted = crate::ocr::rotate_arbitrary(&DynamicImage::ImageRgb8(rgb), skew);
        let src = tilted.as_rgb8().unwrap();
        let crop = image::imageops::crop_imm(src, 70, 60, 280, 140).to_image();
        let tilt_deg = |im: &RgbImage| {
            let (mut n, mut sx, mut sy, mut sxx, mut syy, mut sxy) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
            for (x, y, p) in im.enumerate_pixels() {
                if p.0[0] < 128 {
                    let (xf, yf) = (x as f64, y as f64);
                    n += 1.0;
                    sx += xf;
                    sy += yf;
                    sxx += xf * xf;
                    syy += yf * yf;
                    sxy += xf * yf;
                }
            }
            assert!(n > 100.0, "метка не попала в кроп");
            let (mx, my) = (sx / n, sy / n);
            let (cxx, cyy, cxy) = (sxx / n - mx * mx, syy / n - my * my, sxy / n - mx * my);
            0.5 * (2.0 * cxy).atan2(cxx - cyy).to_degrees()
        };
        let before = tilt_deg(&crop);
        let after = tilt_deg(&deskew_crop(crop, skew));
        assert!(before.abs() > 4.0, "исходный наклон не измерен: {before:.1}°");
        assert!(
            after.abs() < before.abs() / 2.0,
            "deskew_crop не выпрямил: {before:.1}° -> {after:.1}°"
        );
    }
    use image::{ImageBuffer, Rgb};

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

    fn ort_available() -> bool {
        if std::env::var_os("ORT_DYLIB_PATH").is_some() {
            return true;
        }
        eprintln!("ORT_DYLIB_PATH не задан: сравнение движков пропущено");
        false
    }

    #[test]
    fn own_lib_dir_from_maps_skips_anonymous_lines() {
        // Реальная карта памяти начинается с анонимных строк без имени файла:
        // раньше парсер на них обрывался и библиотеку не находил (замечание QA №1).
        let dir = std::env::temp_dir().join("neurogruzchik maps/вложенный каталог");
        std::fs::create_dir_all(&dir).expect("каталог");
        let own = dir.join("libneurogruzchik.so");
        std::fs::write(&own, b"x").expect("файл");
        let maps = format!(
            "7f00-7f01 r--p 00000000 fd:01 123 \n\
             7f01-7f02 r-xp 00000000 fd:01 124 {}\n",
            own.display()
        );
        // Пробелы в пути не ломают разбор, анонимные строки пропускаются.
        assert_eq!(own_lib_dir_from_maps(&maps), Some(dir.clone()));
        std::fs::remove_dir_all(std::env::temp_dir().join("neurogruzchik maps")).ok();

        assert!(own_lib_dir_from_maps("7f00-7f01 r--p 00000000 fd:01 123 \n").is_none());
    }

    /// A26: пакетный прогон против поштучного. Замер показал, что пачка **не**
    /// выигрывает (§0.13), поэтому продукт распознаёт по кропу, а тест держит
    /// числа перед глазами и требует совпадения текстов.
    #[test]
    fn recognition_batch_matches_single() {
        if !ort_available() {
            return;
        }
        use std::time::Instant;
        let ort = OcrOrt::build(1, 1).expect("ORT");
        let img = label_image().to_rgb8();
        let crops: Vec<image::RgbImage> = (0..16)
            .map(|i| {
                let x = 40 + (i % 4) * 200;
                let y = 20 + (i / 4) * 70;
                image::imageops::crop_imm(&img, x, y, 160, 40).to_image()
            })
            .collect();
        let _ = ort.recognize_many(&crops).expect("прогрев");
        let t0 = Instant::now();
        let single: Vec<_> = crops
            .iter()
            .map(|c| ort.recognize(c).expect("поштучно"))
            .collect();
        let one_by_one = t0.elapsed().as_secs_f64() * 1000.0;
        let t0 = Instant::now();
        let batched = ort.recognize_many(&crops).expect("пачкой");
        let together = t0.elapsed().as_secs_f64() * 1000.0;
        eprintln!(
            "распознавание 16 кропов: поштучно {one_by_one:.1} мс, пачкой {together:.1} мс (x{:.1})",
            one_by_one / together.max(0.01)
        );
        assert_eq!(single.len(), batched.len(), "разное число результатов");
        for (a, b) in single.iter().zip(batched.iter()) {
            assert_eq!(a.text, b.text, "батч изменил текст");
        }
        assert_eq!(single.len(), 16, "распознано не всё");
    }

    /// A1: кадр, повёрнутый на 180°, не должен стоить второй детекции — рамки
    /// зеркалятся (docs/CONTEXT.md §0.14). Допускаем две детекции (по одной на ось):
    /// раньше было до четырёх.
    #[test]
    fn turned_180_label_needs_one_detection_per_axis() {
        if !ort_available() {
            return;
        }
        use std::sync::atomic::Ordering;
        let engine = OcrOrt::build(1, 1).expect("ORT");
        let img = label_image();
        let turned = DynamicImage::ImageRgb8(image::imageops::rotate180(&img.to_rgb8()));
        crate::ocr::DETECT_CALLS.store(0, Ordering::Relaxed);
        let _ = crate::ocr::read_label_inner(&engine, &turned, false, false);
        let calls = crate::ocr::DETECT_CALLS.load(Ordering::Relaxed);
        eprintln!("детекций на кадре 180°: {calls}");
        assert!(calls <= 2, "детекций {calls}: переиспользование рамок не работает");
    }

    /// Nit раунда 8: наклон должен доходить до кропов через весь путь
    /// `recognize_polygons_deskewed → recognize_crops → deskew_crop`. Подмена
    /// `skew_deg` на `0.0` по дороге роняет этот тест.
    #[test]
    fn deskewed_pass_hands_skew_to_crops() {
        if !ort_available() {
            return;
        }
        let engine = OcrOrt::build(1, 1).expect("ORT");
        let img = label_image();
        let poly = Polygon::new(
            LineString::from(vec![
                Coord { x: 40.0, y: 60.0 },
                Coord { x: 240.0, y: 60.0 },
                Coord { x: 240.0, y: 100.0 },
                Coord { x: 40.0, y: 100.0 },
                Coord { x: 40.0, y: 60.0 },
            ]),
            vec![],
        );
        LAST_CROP_SKEW.with(|v| v.set(f64::NAN));
        let _ = engine.recognize_polygons_deskewed(&img, vec![poly], 8.0);
        let got = LAST_CROP_SKEW.with(|v| v.get());
        assert!((got - 8.0).abs() < 1e-9, "наклон не дошёл до кропа: {got}");
    }

    /// A26: сколько стоит один кроп при поштучном распознавании (накладные расходы
    /// на вызов ORT и на препроцессинг видны как разница с пакетным прогоном).
    #[test]
    fn recognition_per_crop_cost() {
        if !ort_available() {
            return;
        }
        use std::time::Instant;
        let ort = OcrOrt::build(1, 1).expect("ORT");
        let img = label_image().to_rgb8();
        let crops: Vec<image::RgbImage> = (0..16)
            .map(|i| {
                let x = 40 + (i % 4) * 200;
                let y = 20 + (i / 4) * 70;
                image::imageops::crop_imm(&img, x, y, 160, 40).to_image()
            })
            .collect();
        let _ = ort.recognize(&crops[0]).expect("прогрев");
        let t0 = Instant::now();
        for c in &crops {
            let _ = ort.recognize(c).expect("кроп");
        }
        let per_crop = t0.elapsed().as_secs_f64() * 1000.0 / crops.len() as f64;
        eprintln!("распознавание поштучно: {per_crop:.2} мс на кроп (16 кропов 160x40)");
    }

    /// Скорость в установившемся режиме (после прогрева): числа идут в
    /// docs/CONTEXT.md §0.5. Замер только по ORT: движок tract удалён (A0.4).
    #[test]
    fn engine_speed_steady_state() {
        if !ort_available() {
            return;
        }
        use crate::ocr_port::preprocessing::{DetPreProcessor, DetPreProcessorConfig};
        use std::time::Instant;

        let img = label_image();
        let pre = DetPreProcessor::new(DetPreProcessorConfig::default())
            .process(&img)
            .expect("препроцессинг");
        let ort = OcrOrt::build(1, 1).expect("ORT");
        let warm = 1;
        let runs = 3;
        let mut ortm = f64::MAX;
        for i in 0..=runs {
            let t0 = Instant::now();
            let _ = ort.run_det(&pre).expect("ORT прогон");
            let t1 = Instant::now();
            if i >= warm {
                ortm = ortm.min((t1 - t0).as_secs_f64() * 1000.0);
            }
        }
        eprintln!("детекция (прогрев, лучшее из {runs}): ORT 1 поток {ortm:.1} мс");

        let crop = image::imageops::crop_imm(&img.to_rgb8(), 40, 30, 400, 60).to_image();
        let mut or = f64::MAX;
        for i in 0..=runs {
            let t0 = Instant::now();
            let _ = ort.run_from_image(&DynamicImage::ImageRgb8(crop.clone())).expect("ORT кроп");
            let t1 = Instant::now();
            if i >= warm {
                or = or.min((t1 - t0).as_secs_f64() * 1000.0);
            }
        }
        eprintln!(
            "кроп 400x60, полный конвейер (прогрев, лучшее из {runs}): ORT 1 поток {or:.1} мс"
        );
        // Стоимость распознавания только по готовым рамкам: её платим на повторном
        // проходе после выравнивания наклона (docs/CONTEXT.md §0.8).
        let mut rec = f64::MAX;
        for i in 0..=runs {
            let t0 = Instant::now();
            for _ in 0..4 {
                let _ = ort.recognize(&crop).expect("ORT кроп");
            }
            let t1 = Instant::now();
            if i >= warm {
                rec = rec.min((t1 - t0).as_secs_f64() * 1000.0);
            }
        }
        eprintln!("распознавание 4 кропов без детекции (прогрев, лучшее из {runs}): ORT {rec:.1} мс");
        // Числа только печатаются: секунды на раннере CI плавают (QA раунды 12–14),
        // поэтому утверждений по времени здесь нет — это замер для §0.8.
    }

}
