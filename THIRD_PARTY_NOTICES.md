# Сторонние компоненты и их лицензии

Проект «Нейрогрузчик» распространяется под MIT (`app/Cargo.toml`). В APK входят
сторонние компоненты под другими лицензиями; их условия сохраняются.

## pure-onnx-ocr 0.3.2 — Apache-2.0

Пре/постобработка OCR в `app/src/ocr_port/` перенесена из крейта `pure-onnx-ocr`
версии 0.3.2 (https://crates.io/crates/pure-onnx-ocr/0.3.2), лицензия Apache-2.0
(`license = "Apache-2.0"` в его `Cargo.toml`, `README_en.md`: «Licensed under
Apache-2.0»). Перенесённые файлы: `crop.rs`, `ctc.rs`, `dictionary.rs`, `engine.rs`,
`imgproc.rs`, `paddle_config.rs`, `postprocessing.rs`, `preprocessing.rs`,
`recognition.rs`; в заголовке каждого указан источник и лицензия.

При распространении APK прилагается текст лицензии Apache-2.0:
https://www.apache.org/licenses/LICENSE-2.0

Изменения относительно оригинала: тензоры `tract` заменены на `ndarray`, удалены
неиспользуемые части (сессии инференса, `enum RecCropMode`, помощники, которые
вызывали только inline-тесты апстрима), пути модулей переведены на `crate::ocr_port`.

## Модели PP-OCRv6 — Apache-2.0

В APK входят веса OCR из `app/models/`:

- `ppocrv6_small_det.onnx` (9 880 512 Б) — детектор PP-OCRv6 small,
  источник: https://huggingface.co/PaddlePaddle/PP-OCRv6_small_det_onnx;
- `ppocrv6_small_rec_cyrillic.onnx` (12 520 635 Б) — кириллический распознаватель
  PP-OCRv6 small, источник:
  https://huggingface.co/metrika-labs/PP-OCRv6_small_rec_cyrillic_onnx.

Обе модели распространяются под Apache-2.0; тексты лицензий и уведомления лежат
рядом с весами: `app/models/PP-OCRv6_small_det_LICENSE`,
`app/models/PP-OCRv6_small_det_NOTICE`, `app/models/PP-OCRv6_small_rec_cyrillic_LICENSE`,
`app/models/PP-OCRv6_small_rec_cyrillic_NOTICE`.

## ONNX Runtime — MIT

`libonnxruntime.so` (arm64-v8a) распространяется под MIT, см. `docs/CONTEXT.md` §0.3.

## Skia — BSD-3-Clause

Стеклянный материал нижней панели рисует Skia (`glass/`, с v0.17.0). В APK входит
библиотека Skia, собранная проектом rust-skia (`skia-safe` 0.157.0, лицензия MIT,
https://github.com/rust-skia/rust-skia), сама Skia — © Google LLC, лицензия
BSD-3-Clause (https://skia.org/license). Тот же экземпляр Skia использует
Android-рендерер Slint (`i-slint-renderer-skia`), поэтому библиотека в APK одна.

Сборка: готовые бинарники rust-skia (Binary Cache) для `aarch64-linux-android`,
из исходников Skia не собирается.
