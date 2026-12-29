//! Постобработка распознавателя: логиты CTC → текст.
//!
//! Перенесено из `pure-onnx-ocr` 0.3.2 (`src/recognition.rs`, лицензия Apache-2.0) в рамках
//! A0.4. От крейта оставлена только обёртка над `ctc.rs`: сам инференс у приложения
//! свой (`ocr_ort.rs` на ONNX Runtime), сессия tract не нужна.

use std::sync::Arc;

use ndarray::Array3;

use crate::ocr_port::ctc::{CtcGreedyDecoder, CtcGreedyDecoderConfig, CtcGreedyDecoderError, DecodedSequence};
use crate::ocr_port::dictionary::RecDictionary;

/// Результат инференса распознавателя.
#[derive(Debug, Clone)]
pub struct RecInferenceOutput {
    /// Оценки в порядке `[batch, time, class]`; могут быть уже вероятностями.
    pub logits: Array3<f32>,
    /// Число ведущих шагов времени для декодирования каждой записи батча.
    pub valid_timesteps: Vec<usize>,
}

/// Настройки постобработки распознавания (этап CTC-декодирования).
#[derive(Debug, Clone)]
pub struct RecPostProcessorConfig {
    /// Класс CTC-blank; обычно индекс 0 словаря.
    pub blank_id: usize,
    /// Текст для неизвестного класса модели (по умолчанию `[UNK]`).
    pub fallback_token: String,
}

impl Default for RecPostProcessorConfig {
    fn default() -> Self {
        Self {
            blank_id: 0,
            fallback_token: "[UNK]".to_string(),
        }
    }
}

/// Ошибки декодирования логитов в текст.
#[derive(Debug)]
pub enum RecPostProcessorError {
    Decoder(CtcGreedyDecoderError),
}

impl std::fmt::Display for RecPostProcessorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RecPostProcessorError::Decoder(err) => write!(f, "ctc decoder failed: {}", err),
        }
    }
}

impl std::error::Error for RecPostProcessorError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            RecPostProcessorError::Decoder(err) => Some(err),
        }
    }
}

impl From<CtcGreedyDecoderError> for RecPostProcessorError {
    fn from(value: CtcGreedyDecoderError) -> Self {
        RecPostProcessorError::Decoder(value)
    }
}

/// Постобработка распознавания: логиты → декодированный текст.
#[derive(Debug, Clone)]
pub struct RecPostProcessor {
    decoder: CtcGreedyDecoder,
    dictionary: Arc<RecDictionary>,
}

impl RecPostProcessor {
    /// Делит словарь и настраивает подстановку для неизвестного класса.
    pub fn new(dictionary: Arc<RecDictionary>, config: RecPostProcessorConfig) -> Self {
        let decoder = CtcGreedyDecoder::new(CtcGreedyDecoderConfig {
            blank_id: config.blank_id,
            fallback_token: Some(config.fallback_token),
        });
        Self { decoder, dictionary }
    }

    /// Декодирует каждый образец батча по его префиксу шагов времени.
    pub fn process(
        &self,
        output: &RecInferenceOutput,
    ) -> Result<Vec<DecodedSequence>, RecPostProcessorError> {
        self.decoder
            .decode(&output.logits, &output.valid_timesteps, &self.dictionary)
            .map_err(RecPostProcessorError::from)
    }
}
