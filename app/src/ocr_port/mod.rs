//! Свой код пре/постобработки OCR вместо `pure-onnx-ocr` (этап A0.4).
//!
//! Крейт `pure-onnx-ocr` нужен был ради пре/постобработки, но тянет `tract-onnx`
//! целиком. Модули здесь переносятся по одному: сначала те, что не касаются
//! инференса, затем пре/постобработка с заменой тензоров tract на `ndarray`.

pub mod crop;
pub mod ctc;
pub mod imgproc;
pub mod dictionary;
pub mod engine;
pub mod paddle_config;
pub mod postprocessing;
pub mod preprocessing;
pub mod recognition;

#[cfg(test)]
mod golden;

pub use crop::{crop_quad, min_area_quad};
