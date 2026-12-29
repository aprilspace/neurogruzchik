//! Сверка перенесённых модулей с `pure-onnx-ocr`, пока крейт ещё в зависимостях.
//! После шага 3 A0.4 (удаление крейта) модуль снимается: его роль переходят к
//! эталонным ожиданиям внутри самих модулей.

use crate::ocr_port::ctc::{CtcGreedyDecoder, CtcGreedyDecoderConfig};
use crate::ocr_port::dictionary::RecDictionary;
use crate::ocr_port::paddle_config::{ColorOrder, PaddleInferenceConfig};
use ndarray::Array3;

const TOKENS: [&str; 5] = ["а", "б", "в", "г", "д"];

fn logits() -> Array3<f32> {
    // [batch=2, time=6, class=6]: класс 0 — blank.
    let rows: [[usize; 6]; 12] = [
        [0, 1, 2, 3, 4, 5],
        [9, 0, 1, 2, 3, 4],
        [0, 0, 7, 1, 0, 0],
        [1, 1, 1, 1, 1, 1],
        [2, 0, 2, 0, 2, 0],
        [0, 3, 3, 3, 0, 0],
        [5, 4, 3, 2, 1, 0],
        [0, 0, 0, 0, 0, 9],
        [4, 4, 0, 0, 1, 1],
        [1, 0, 1, 0, 1, 0],
        [0, 0, 5, 5, 5, 0],
        [3, 2, 1, 0, 1, 2],
    ];
    let mut data = Vec::with_capacity(2 * 6 * 6);
    for row in rows {
        for (class, base) in row.iter().enumerate() {
            data.push(*base as f32 + class as f32 * 0.5);
        }
    }
    Array3::from_shape_vec((2, 6, 6), data).expect("форма [2, 6, 6]")
}

#[test]
fn ctc_decode_matches_crate() {
    let ours_dict = RecDictionary::from_tokens(TOKENS).expect("словарь");
    let their_dict = pure_onnx_ocr::RecDictionary::from_tokens(TOKENS).expect("словарь крейта");
    let config = CtcGreedyDecoderConfig { blank_id: 0, fallback_token: None };

    let ours = CtcGreedyDecoder::new(config.clone())
        .decode(&logits(), &[6, 4], &ours_dict)
        .expect("наш декодер");
    let theirs = pure_onnx_ocr::CtcGreedyDecoder::new(pure_onnx_ocr::CtcGreedyDecoderConfig {
        blank_id: 0,
        fallback_token: None,
    })
    .decode(&logits(), &[6, 4], &their_dict)
    .expect("декодер крейта");

    assert_eq!(ours.len(), theirs.len());
    for (a, b) in ours.iter().zip(theirs.iter()) {
        assert_eq!(a.text, b.text);
        assert_eq!(a.confidence, b.confidence);
        assert_eq!(a.token_indices, b.token_indices);
        assert_eq!(a.fallback_count, b.fallback_count);
    }
}

#[test]
fn dictionary_matches_crate() {
    let ours = RecDictionary::from_tokens(TOKENS).expect("словарь");
    let theirs = pure_onnx_ocr::RecDictionary::from_tokens(TOKENS).expect("словарь крейта");
    assert_eq!(ours.len(), theirs.len());
    for id in 0..ours.len() {
        assert_eq!(ours.token(id), theirs.token(id));
    }
    assert_eq!(ours.blank_id(), theirs.blank_id());
}

#[test]
fn paddle_config_matches_crate_on_our_model_yml() {
    let yaml = include_str!("../../models/ppocrv6_tiny_rec_cyrillic.yml");
    let ours = PaddleInferenceConfig::from_yaml_str(yaml).expect("наш разбор yml");
    let theirs = pure_onnx_ocr::PaddleInferenceConfig::from_yaml_str(yaml).expect("разбор крейта");
    assert_eq!(ours.model_name, theirs.model_name);
    assert_eq!(format!("{:?}", ours.color_order), format!("{:?}", theirs.color_order));
    assert_eq!(format!("{:?}", ours.rec_image_shape), format!("{:?}", theirs.rec_image_shape));
    assert_eq!(ours.post_process_name, theirs.post_process_name);
    // Порядок каналов задаёт, какой индекс источника берётся для выхода.
    for channel in 0..3 {
        assert_eq!(
            ColorOrder::Rgb.source_channel(channel),
            pure_onnx_ocr::ColorOrder::Rgb.source_channel(channel)
        );
        assert_eq!(
            ColorOrder::Bgr.source_channel(channel),
            pure_onnx_ocr::ColorOrder::Bgr.source_channel(channel)
        );
    }
}

#[test]
fn det_preprocess_matches_crate() {
    use crate::ocr_port::preprocessing::{DetPreProcessor, DetPreProcessorConfig};
    use image::{DynamicImage, Rgb, RgbImage};

    let image = DynamicImage::ImageRgb8(RgbImage::from_fn(300, 200, |x, y| {
        Rgb([(x % 256) as u8, (y % 256) as u8, ((x * y) % 256) as u8])
    }));
    let ours = DetPreProcessor::new(DetPreProcessorConfig::default())
        .process(&image)
        .expect("наш препроцессор");
    let theirs = pure_onnx_ocr::DetPreProcessor::new(pure_onnx_ocr::DetPreProcessorConfig::default())
        .process(&image)
        .expect("препроцессор крейта");
    let their_view = theirs
        .tensor
        .to_plain_array_view::<f32>()
        .expect("плоский вид тензора крейта");

    assert_eq!(ours.tensor.shape(), their_view.shape());
    let a = ours.tensor.as_slice().expect("наш тензор непрерывен");
    let b = their_view
        .as_slice()
        .expect("тензор крейта непрерывен");
    assert_eq!(a, b, "вход детектора отличается");
    assert_eq!(ours.inverse_scale(), theirs.inverse_scale());
}

#[test]
fn db_boxes_match_crate() {
    use crate::ocr_port::postprocessing::{
        DetPolygonUnclipper, DetPolygonUnclipperConfig, DetPostProcessor, DetPostProcessorConfig,
    };
    use ndarray::Array2;

    // Синтетическая карта вероятностей: два прямоугольных пятна на пустом фоне.
    let (h, w) = (64usize, 96usize);
    let mut map = Array2::<f32>::zeros((h, w));
    for y in 10..24 {
        for x in 12..48 {
            map[(y, x)] = 0.9;
        }
    }
    for y in 40..52 {
        for x in 55..85 {
            map[(y, x)] = 0.75;
        }
    }

    let ours = DetPostProcessor::new(DetPostProcessorConfig::default())
        .db_boxes(
            &map,
            &DetPolygonUnclipper::new(DetPolygonUnclipperConfig::default()),
        )
        .expect("наши боксы");
    let theirs = pure_onnx_ocr::DetPostProcessor::new(pure_onnx_ocr::DetPostProcessorConfig::default())
        .db_boxes(
            &map,
            &pure_onnx_ocr::DetPolygonUnclipper::new(
                pure_onnx_ocr::DetPolygonUnclipperConfig::default(),
            ),
        )
        .expect("боксы крейта");

    assert_eq!(ours.len(), theirs.len(), "число боксов");
    for (a, b) in ours.iter().zip(theirs.iter()) {
        assert_eq!(a.quad, b.quad, "квад бокса");
        assert_eq!(a.score, b.score, "счёт бокса");
    }
}
