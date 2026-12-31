//! Эталонные значения перенесённых модулей.
//!
//! Числа сняты с `pure-onnx-ocr 0.3.2` до удаления крейта (A0.4): пока он был в
//! зависимостях, `parity::*` сверял наш код с ним напрямую, а после удаления
//! эталон зафиксирован здесь. Меняются только вместе с осознанным изменением
//! поведения OCR.

use crate::ocr_port::ctc::{CtcGreedyDecoder, CtcGreedyDecoderConfig};
use crate::ocr_port::dictionary::RecDictionary;
use crate::ocr_port::paddle_config::{ColorOrder, PaddleInferenceConfig};
use crate::ocr_port::postprocessing::{
    DetPolygonUnclipper, DetPolygonUnclipperConfig, DetPostProcessor, DetPostProcessorConfig,
};
use crate::ocr_port::preprocessing::{DetPreProcessor, DetPreProcessorConfig};
use image::{DynamicImage, Rgb, RgbImage};
use ndarray::{Array2, Array3};

const TOKENS: [&str; 5] = ["а", "б", "в", "г", "д"];

fn logits() -> Array3<f32> {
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
fn ctc_decode_matches_reference() {
    let dict = RecDictionary::from_tokens(TOKENS).expect("словарь");
    let decoded = CtcGreedyDecoder::new(CtcGreedyDecoderConfig {
        blank_id: 0,
        fallback_token: None,
    })
    .decode(&logits(), &[6, 4], &dict)
    .expect("декодер");

    assert_eq!(decoded.len(), 2);
    assert_eq!(decoded[0].text, "дбдгв");
    assert_eq!(decoded[0].token_indices, vec![5, 2, 5, 4, 3]);
    assert!((decoded[0].confidence - 0.635493).abs() < 1e-5);
    assert_eq!(decoded[1].text, "даг");
    assert_eq!(decoded[1].token_indices, vec![5, 1, 4]);
    assert!((decoded[1].confidence - 0.617661).abs() < 1e-5);
    assert_eq!(decoded[0].fallback_count, 0);
    assert_eq!(decoded[1].fallback_count, 0);
}

#[test]
fn dictionary_has_blank_at_zero() {
    let dict = RecDictionary::from_tokens(TOKENS).expect("словарь");
    assert_eq!(dict.len(), TOKENS.len() + 1);
    assert_eq!(dict.blank_id(), 0);
    assert_eq!(dict.token(0), Some("blank"));
    assert_eq!(dict.token(1), Some("а"));
    assert_eq!(dict.token(5), Some("д"));
}

#[test]
fn model_yaml_parses_to_reference_config() {
    let yaml = include_str!("../../models/ppocrv6_small_rec_cyrillic.yml");
    let cfg = PaddleInferenceConfig::from_yaml_str(yaml).expect("разбор yml");
    assert_eq!(cfg.model_name.as_deref(), Some("PP-OCRv6_small_rec"));
    assert_eq!(cfg.color_order, Some(ColorOrder::Bgr));
    assert_eq!(cfg.rec_image_shape, Some([3, 48, 640]));
    assert_eq!(cfg.post_process_name.as_deref(), Some("CTCLabelDecode"));
    // Порядок каналов: Bgr берёт источник в обратном порядке.
    assert_eq!(ColorOrder::Bgr.source_channel(0), 2);
    assert_eq!(ColorOrder::Rgb.source_channel(0), 0);
}

#[test]
fn det_preprocess_matches_reference() {
    let image = DynamicImage::ImageRgb8(RgbImage::from_fn(300, 200, |x, y| {
        Rgb([(x % 256) as u8, (y % 256) as u8, ((x * y) % 256) as u8])
    }));
    let pre = DetPreProcessor::new(DetPreProcessorConfig::default())
        .process(&image)
        .expect("препроцессор");
    assert_eq!(pre.tensor.shape(), &[1, 3, 192, 288]);
    let values = pre.tensor.as_slice().expect("непрерывный тензор");
    assert_eq!(values.len(), 165_888);
    let sum: f64 = values.iter().map(|v| *v as f64).sum();
    assert!((sum - (-7273.000488)).abs() < 1e-2, "сумма входа: {sum}");
    let (sx, sy) = pre.inverse_scale();
    assert!((sx - 1.0416666666666667).abs() < 1e-12);
    assert!((sy - 1.0416666666666667).abs() < 1e-12);
}

#[test]
fn db_boxes_match_reference() {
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
    let boxes = DetPostProcessor::new(DetPostProcessorConfig::default())
        .db_boxes(
            &map,
            &DetPolygonUnclipper::new(DetPolygonUnclipperConfig::default()),
        )
        .expect("боксы");
    assert_eq!(boxes.len(), 2);
    assert_eq!(
        boxes[0].quad,
        [
            (4.890625, 2.890625),
            (54.109375, 2.890625),
            (54.109375, 30.109375),
            (4.890625, 30.109375)
        ]
    );
    assert!((boxes[0].score - 0.9).abs() < 1e-6);
    assert_eq!(
        boxes[1].quad,
        [
            (49.01875001192093, 34.01875001192093),
            (89.98124998807907, 34.01875001192093),
            (89.98124998807907, 56.98124998807907),
            (49.01875001192093, 56.98124998807907)
        ]
    );
    assert!((boxes[1].score - 0.75).abs() < 1e-6);
}

#[test]
fn min_area_quad_matches_reference() {
    use crate::ocr_port::crop::min_area_quad;
    use geo_types::{Coord, LineString, Polygon};

    let cases: [(Vec<(f64, f64)>, [(f64, f64); 4]); 3] = [
        (
            vec![(10.0, 10.0), (90.0, 10.0), (90.0, 40.0), (10.0, 40.0)],
            [(10.0, 10.0), (90.0, 10.0), (90.0, 40.0), (10.0, 40.0)],
        ),
        (
            vec![(20.0, 20.0), (70.0, 30.0), (60.0, 80.0), (15.0, 65.0)],
            [(20.0, 20.0), (70.0, 30.0), (60.0, 80.0), (10.0, 70.0)],
        ),
        (
            vec![(40.0, 5.0), (55.0, 50.0), (30.0, 60.0), (20.0, 15.0)],
            [
                (14.499999999999996, 13.5),
                (40.0, 4.999999999999999),
                (55.5, 51.500000000000014),
                (29.999999999999996, 60.000000000000014),
            ],
        ),
    ];
    for (points, expected) in cases {
        let mut closed = points.clone();
        closed.push(points[0]);
        let polygon = Polygon::new(
            LineString::from(
                closed
                    .into_iter()
                    .map(|(x, y)| Coord { x, y })
                    .collect::<Vec<_>>(),
            ),
            vec![],
        );
        let quad = min_area_quad(&polygon).expect("квад");
        assert_eq!(quad, expected);
    }
}

const CROP_QUAD_SUM: u64 = 1_356_750;
const CROP_QUAD_CORNER: [u8; 3] = [20, 30, 20];
const CROP_QUAD_LAST: [u8; 3] = [198, 177, 158];

#[test]
fn crop_quad_matches_reference() {
    use crate::ocr_port::crop::crop_quad;
    use image::{Rgb, RgbImage};

    // Косой градиент: любое изменение порядка сэмплирования или поворота
    // сдвигает пиксели, поэтому сумма и контрольные точки ловят регрессию.
    let image = RgbImage::from_fn(120, 80, |x, y| {
        Rgb([(x * 2) as u8, (y * 3) as u8, ((x + y) % 256) as u8])
    });
    let quad = [(10.0, 10.0), (100.0, 10.0), (100.0, 60.0), (10.0, 60.0)];
    let crop = crop_quad(&image, &quad).expect("кроп");

    assert_eq!(crop.dimensions(), (90, 50));
    let sum: u64 = crop.as_raw().iter().map(|v| *v as u64).sum();
    assert_eq!(sum, CROP_QUAD_SUM, "сумма пикселей кропа: {sum}");
    assert_eq!(crop.get_pixel(0, 0).0, [CROP_QUAD_CORNER[0], CROP_QUAD_CORNER[1], CROP_QUAD_CORNER[2]]);
    assert_eq!(crop.get_pixel(89, 49).0, [CROP_QUAD_LAST[0], CROP_QUAD_LAST[1], CROP_QUAD_LAST[2]]);
}
