//! Координатор сканера этикеток: камера + OCR-поток + обновление UI.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use slint::{Image, Rgba8Pixel, SharedPixelBuffer, Weak};

use neurocore::label::LabelParse;
use neurocore::scan::ScanAccumulator;

use crate::ocr::{spawn_ocr_worker, OcrHandle, RgbaFrame, ScanSource, ScanUpdate};
use crate::{MainWindow, TextRow};

/// Номер экрана сканера в `app.slint` (screen == 12).
const SCREEN_SCAN: i32 = 12;

struct CamState {
    stop: Option<Arc<AtomicBool>>,
    running: Option<Arc<AtomicBool>>,
    /// Базовая ориентация сенсора (не меняется пользователем: кадр разворачивает OCR).
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    rotation: Arc<AtomicU32>,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    failed: bool,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    last_spawn: Option<Instant>,
}

#[derive(Clone)]
pub struct ScannerHub {
    ui: Weak<MainWindow>,
    ocr: OcrHandle,
    cam: Arc<Mutex<CamState>>,
    photo_mode: Arc<AtomicBool>,
    /// Накопитель кадров: выбирает устойчивые значения и фиксирует их.
    acc: Arc<Mutex<ScanAccumulator>>,
    /// Кроп последнего разобранного кадра — пара к подтверждённым полям (A15–A17).
    last_crop: Arc<Mutex<Option<image::GrayImage>>>,
    /// Нажата «Распознать облаком»: следующий кадр уйдёт в облако.
    cloud_once: Arc<AtomicBool>,
    /// Последний разбор из облака: он важнее локального, даже если локальный
    /// кадр позже и «увереннее» — облако читает ту же этикетку точнее.
    cloud_best: Arc<Mutex<Option<LabelParse>>>,
    /// Номер скана: ответ облака на кадр прошлого скана не должен попасть в новый
    /// (иначе разбор камеры подмешивается к фото или к следующему заходу).
    cloud_gen: Arc<AtomicU64>,
}

/// Ответ облака относится к текущему скану, а не к прошлому.
fn cloud_result_is_current(sent: u64, current: u64) -> bool {
    sent == current
}

fn rgba_image(frame: RgbaFrame) -> Image {
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(frame.width, frame.height);
    let dst = buf.make_mut_bytes();
    let n = dst.len().min(frame.pixels.len());
    dst[..n].copy_from_slice(&frame.pixels[..n]);
    Image::from_rgba8(buf)
}

fn summary(fields: &neurocore::label::LabelParse) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !fields.name.is_empty() {
        parts.push(format!("ткань {}", fields.name));
    }
    if !fields.color.is_empty() {
        parts.push(format!("цвет {}", fields.color));
    }
    if let Some(m) = fields.meters {
        parts.push(format!("метраж {} м", neurocore::label::format_meters(m)));
    }
    parts.join(" | ")
}

impl ScannerHub {
    pub fn new(ui: Weak<MainWindow>) -> Self {
        let ui_for_ocr = ui.clone();
        let acc = Arc::new(Mutex::new(ScanAccumulator::new()));
        let last_crop = Arc::new(Mutex::new(None));
        let cloud_once = Arc::new(AtomicBool::new(false));
        let cloud_best = Arc::new(Mutex::new(None));
        let cloud_gen = Arc::new(AtomicU64::new(0));
        let acc_for_ocr = acc.clone();
        let crop_for_ocr = last_crop.clone();
        let cloud_for_ocr = cloud_best.clone();
        let ocr = spawn_ocr_worker(move |update: ScanUpdate| {
            let weak = ui_for_ocr.clone();
            let acc_for_cb = acc_for_ocr.clone();
            let crop_for_cb = crop_for_ocr.clone();
            let cloud_for_cb = cloud_for_ocr.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    if ui.get_screen() != SCREEN_SCAN {
                        return;
                    }
                    apply_update(&ui, update, &acc_for_cb, &crop_for_cb, &cloud_for_cb);
                }
            });
        });
        ScannerHub {
            ui,
            ocr,
            acc,
            cloud_gen,
            cam: Arc::new(Mutex::new(CamState {
                stop: None,
                running: None,
                rotation: Arc::new(AtomicU32::new(if cfg!(target_os = "android") { 90 } else { 0 })),
                failed: false,
                last_spawn: None,
            })),
            photo_mode: Arc::new(AtomicBool::new(false)),
            last_crop,
            cloud_once,
            cloud_best,
        }
    }

    /// Ручной облачный скан: следующий кадр уходит в облако, поля заполняются,
    /// скан останавливается. Пояснение для человека — «повышенное качество».
    pub fn request_cloud_scan(&self) {
        if let Some(ui) = self.ui.upgrade() {
            if ui.get_scan_frozen() {
                ui.set_scan_status("Значения уже зафиксированы. «Камера заново» — и снова облако".into());
                return;
            }
            ui.set_scan_status("Облако: отправляю кадр, это 2–5 секунд…".into());
        }
        // Тот же кадр не должен уйти в облако дважды (ручной скан + авто-фолбэк).
        crate::cloud_ocr::hold_auto();
        self.cloud_once.store(true, Ordering::SeqCst);
    }

    /// Кроп кадра, по которому получены текущие поля: пара для автообучения.
    pub fn take_last_crop(&self) -> Option<image::GrayImage> {
        self.last_crop.lock().ok().and_then(|mut c| c.take())
    }

    fn set_status(&self, msg: &str) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_scan_status(msg.into());
        }
    }

    /// Войти на экран сканера: сбросить поля и запустить камеру.
    pub fn enter(&self) {
        self.photo_mode.store(false, Ordering::SeqCst);
        self.cloud_gen.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut a) = self.acc.lock() {
            a.reset();
        }
        if let Ok(mut c) = self.cloud_best.lock() {
            *c = None;
        }
        if let Some(ui) = self.ui.upgrade() {
            ui.set_scan_name("".into());
            ui.set_scan_color("".into());
            ui.set_scan_meters("".into());
            ui.set_scan_user_edited(false);
            ui.set_scan_has_result(false);
            ui.set_scan_frozen(false);
            ui.set_scan_support("".into());
            ui.set_scan_status("Наведите камеру на этикетку...".into());
        }
        // Движок разогревается, пока человек целится камерой (этап A, A14).
        self.ocr.prewarm();
        self.start_camera(true);
    }

    /// Разогреть движок, не трогая камеру: возврат на экран сканера из «Из фото».
    pub fn prewarm(&self) {
        self.ocr.prewarm();
    }

    pub fn leave(&self) {
        self.stop_camera();
        // Две сессии ORT с весами не должны жить после ухода со сканера (A14).
        self.ocr.release();
        if let Some(ui) = self.ui.upgrade() {
            ui.set_scan_preview(Image::default());
        }
    }

    /// Периодическая проверка с экрана сканера: дождаться разрешения и поднять камеру.
    pub fn tick(&self) {
        let screen = match self.ui.upgrade() {
            Some(ui) => ui.get_screen(),
            None => return,
        };
        if screen != SCREEN_SCAN {
            // Ушли с экрана сканера (в том числе кнопкой «назад», минуя leave):
            // камера уже погашена тиком, движок освобождаем здесь.
            self.stop_camera();
            self.ocr.release();
            return;
        }
        if self.photo_mode.load(Ordering::SeqCst) {
            return;
        }
        let frozen = self
            .ui
            .upgrade()
            .map(|u| u.get_scan_frozen())
            .unwrap_or(false);
        if frozen {
            // Автофиксация уже проставила флаг — гасим камеру, а не просто выходим.
            self.stop_camera();
            return;
        }
        let running = self
            .cam
            .lock()
            .map(|c| c.running.as_ref().map(|r| r.load(Ordering::SeqCst)).unwrap_or(false))
            .unwrap_or(false);
        if !running {
            // Сбой не должен запирать камеру навсегда: через 5 с пробуем снова.
            let retry = self
                .cam
                .lock()
                .map(|c| retry_after_failure(c.failed, c.last_spawn.map(|t| t.elapsed())))
                .unwrap_or(false);
            if retry {
                if let Ok(mut c) = self.cam.lock() {
                    c.failed = false;
                }
            }
            self.start_camera(false);
        }
    }

    /// Дождаться, пока прошлый поток камеры отпустит устройство: второй
    /// экземпляр Camera2 на том же устройстве падает и запирает сканер.
    #[cfg(target_os = "android")]
    fn wait_camera_stopped(&self) -> bool {
        let running = match self.cam.lock() {
            Ok(c) => c.running.clone(),
            Err(_) => return true,
        };
        let Some(r) = running else { return true };
        let started = Instant::now();
        while r.load(Ordering::SeqCst) {
            if started.elapsed() > Duration::from_secs(2) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        true
    }

    pub fn start_camera(&self, force: bool) {
        #[cfg(not(target_os = "android"))]
        {
            let _ = force;
            self.set_status("Камера доступна только на Android. Нажмите «Из фото»".into());
            return;
        }
        #[cfg(target_os = "android")]
        {
            self.start_camera_android(force);
        }
    }

    #[cfg(target_os = "android")]
    fn start_camera_android(&self, force: bool) {
        if !crate::android_glue::camera_granted() {
            crate::android_glue::request_camera();
            self.set_status("Нужно разрешение на камеру. Разрешите доступ и подождите...".into());
            return;
        }
        {
            let mut cam = match self.cam.lock() {
                Ok(c) => c,
                Err(_) => return,
            };
            if let Some(r) = cam.running.as_ref() {
                if r.load(Ordering::SeqCst) && !force {
                    return;
                }
            }
            if cam.failed && !force {
                return;
            }
            if force {
                if let Some(stop) = cam.stop.as_ref() {
                    stop.store(true, Ordering::SeqCst);
                }
            }
            cam.failed = false;
        }
        if !self.wait_camera_stopped() {
            // Устройство не освободилось: помечаем сбой, чтобы `ensure_camera`
            // повторил запуск через 5 с, а не оставил экран без камеры навсегда.
            if let Ok(mut cam) = self.cam.lock() {
                cam.failed = true;
                cam.last_spawn = Some(Instant::now());
            }
            self.set_status("Камера останавливается, подождите…".into());
            return;
        }
        self.photo_mode.store(false, Ordering::SeqCst);
        self.spawn_camera_thread();
    }

    #[cfg(target_os = "android")]
    fn spawn_camera_thread(&self) {
        use crate::camera::{spawn_camera_thread, CameraCallbacks};

        let stop = Arc::new(AtomicBool::new(false));
        let running = Arc::new(AtomicBool::new(false));
        let rotation = match self.cam.lock() {
            Ok(c) => c.rotation.clone(),
            Err(_) => return,
        };
        {
            let mut cam = match self.cam.lock() {
                Ok(c) => c,
                Err(_) => return,
            };
            cam.stop = Some(stop.clone());
            cam.running = Some(running.clone());
            cam.last_spawn = Some(Instant::now());
        }
        let ui_prev = self.ui.clone();
        let ocr_prev = self.ocr.clone();
        let ui_status = self.ui.clone();
        let cam_state = self.cam.clone();
        let photo_mode = self.photo_mode.clone();
        let cloud_once = self.cloud_once.clone();
        let ui_code = self.ui.clone();
        // Один и тот же код этикетки висит в кадре секундами: показываем его один раз.
        let last_code = std::sync::Arc::new(crate::barcode_scan::LastCode::default());
        let ui_cloud = self.ui.clone();
        let ui_auto = self.ui.clone();
        let cloud_best_auto = self.cloud_best.clone();
        let gen_auto = self.cloud_gen.clone();
        let running_for_fail = running.clone();
        let stop_for_fail = stop.clone();

        let cb = CameraCallbacks {
            on_preview: Box::new(move |rgba, w, h| {
                let weak = ui_prev.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak.upgrade() {
                        if ui.get_screen() == SCREEN_SCAN {
                            ui.set_scan_preview(rgba_image(RgbaFrame {
                                pixels: rgba,
                                width: w,
                                height: h,
                            }));
                        }
                    }
                });
            }),
            on_ocr_frame: Box::new(move |rgb, w, h| {
                // Штрихкод с этикетки читается до облака и локального OCR: найденный
                // ролик показывается, не дожидаясь распознавания текста.
                if let Some(code) = crate::barcode_scan::read_code(&rgb, w, h) {
                    if last_code.accept(&code) {
                        let weak = ui_code.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(ui) = weak.upgrade() {
                                if ui.get_screen() == SCREEN_SCAN {
                                    ui.invoke_barcode_found(code.into());
                                }
                            }
                        });
                    }
                }
                if cloud_once.swap(false, Ordering::SeqCst) {
                    let weak = ui_cloud.clone();
                    let frame = rgb.clone();
                    std::thread::spawn(move || {
                        let res = match image::RgbImage::from_raw(w, h, frame) {
                            Some(i) => {
                                crate::cloud_ocr::recognize_now(&image::DynamicImage::ImageRgb8(i))
                            }
                            None => Err("кадр не готов, нажмите кнопку ещё раз".to_string()),
                        };
                        let _ = slint::invoke_from_event_loop(move || {
                            let Some(ui) = weak.upgrade() else { return };
                            if ui.get_screen() != SCREEN_SCAN {
                                return;
                            }
                            match res {
                                Ok(p) => {
                                    if !p.name.is_empty() {
                                        ui.set_scan_name(p.name.clone().into());
                                    }
                                    if !p.color.is_empty() {
                                        ui.set_scan_color(p.color.clone().into());
                                    }
                                    if let Some(m) = p.meters {
                                        ui.set_scan_meters(
                                            neurocore::label::format_meters(m).into(),
                                        );
                                    }
                                    ui.set_scan_has_result(true);
                                    ui.set_scan_frozen(true);
                                    ui.set_scan_status(
                                        "Облако: прочитано, скан остановлен".into(),
                                    );
                                }
                                Err(e) => {
                                    // Владелец: после облачной попытки новые кадры не сканируются.
                                    ui.set_scan_frozen(true);
                                    ui.set_scan_status(
                                        format!(
                                            "Облако не помогло: {e}. Скан остановлен, «Камера заново» — попробовать снова"
                                        )
                                        .into(),
                                    );
                                }
                            }
                        });
                    });
                }
                // Облако — основной способ чтения: пока скан идёт, кадры уходят
                // в облако своим потоком. Локальный OCR при этом не ждёт облако,
                // поэтому интерфейс и превью не замирают.
                if crate::cloud_ocr::begin_auto() {
                    let frame = rgb.clone();
                    let weak = ui_auto.clone();
                    let slot = cloud_best_auto.clone();
                    let gen_now = gen_auto.clone();
                    let sent = gen_now.load(Ordering::SeqCst);
                    std::thread::spawn(move || {
                        let _slot = crate::cloud_ocr::AutoGuard;
                        let parsed = image::RgbImage::from_raw(w, h, frame)
                            .map(|i| crate::cloud_ocr::try_recognize(&image::DynamicImage::ImageRgb8(i)))
                            .flatten();
                        let Some(p) = parsed else { return };
                        if !cloud_result_is_current(sent, gen_now.load(Ordering::SeqCst)) {
                            return;
                        }
                        if let Ok(mut s) = slot.lock() {
                            *s = Some(p.clone());
                        }
                        let _ = slint::invoke_from_event_loop(move || {
                            let Some(ui) = weak.upgrade() else { return };
                            if ui.get_screen() != SCREEN_SCAN {
                                return;
                            }
                            apply_cloud(&ui, p);
                        });
                    });
                }
                let _ = ocr_prev.submit_camera(rgb, w, h);
            }),
            on_status: Box::new(move |msg| {
                let is_error = !msg.starts_with("Камера запущена");
                if is_error {
                    if let Ok(mut cam) = cam_state.lock() {
                        if stop_for_fail.load(Ordering::SeqCst)
                            && running_for_fail.load(Ordering::SeqCst)
                        {
                            // Штатная остановка — не считаем ошибкой.
                        } else {
                            cam.failed = true;
                        }
                    }
                }
                let weak = ui_status.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak.upgrade() {
                        if ui.get_screen() == SCREEN_SCAN {
                            ui.set_scan_status(msg.into());
                        }
                    }
                });
            }),
        };
        // photo_mode not needed inside thread; keep the flag false while camera works.
        photo_mode.store(false, Ordering::SeqCst);
        spawn_camera_thread(stop, running, rotation, cb);
    }

    /// Ручная фиксация: останавливает скан и оставляет текущие значения.
    /// Пустые поля заполняются накопленным, введённое и исправленное руками — не трогаем.
    pub fn freeze(&self) {
        let parsed = self.acc.lock().map(|mut a| a.freeze()).unwrap_or_default();
        self.stop_camera();
        if let Some(ui) = self.ui.upgrade() {
            let edited = ui.get_scan_user_edited();
            if ui.get_scan_name().is_empty() && !parsed.name.is_empty() {
                ui.set_scan_name(parsed.name.clone().into());
            }
            if ui.get_scan_color().is_empty() && !parsed.color.is_empty() {
                ui.set_scan_color(parsed.color.clone().into());
            }
            if ui.get_scan_meters().is_empty() && parsed.meters.is_some() {
                ui.set_scan_meters(parsed.meters_text().into());
            }
            ui.set_scan_frozen(true);
            ui.set_scan_has_result(true);
            let support = self
                .acc
                .lock()
                .map(|a| a.support().describe())
                .unwrap_or_default();
            ui.set_scan_support(support.into());
            let status = if edited {
                "Зафиксировано: значения, введённые вручную, сохранены. Проверьте и подтвердите."
            } else if ui.get_scan_name().is_empty() && ui.get_scan_color().is_empty()
                && ui.get_scan_meters().is_empty()
            {
                "Скан остановлен. Введите значения вручную и подтвердите."
            } else {
                "Значения зафиксированы. Проверьте поля и подтвердите."
            };
            ui.set_scan_status(status.into());
        }
    }

    pub fn stop_camera(&self) {
        if let Ok(cam) = self.cam.lock() {
            if let Some(stop) = cam.stop.as_ref() {
                stop.store(true, Ordering::SeqCst);
            }
        }
    }

    pub fn open_photo_picker(&self) {
        self.stop_camera();
        #[cfg(target_os = "android")]
        {
            if !crate::android_glue::images_granted() {
                crate::android_glue::request_images();
            }
        }
    }

    pub fn process_photo(&self, path: PathBuf) {
        self.start_photo();
        self.ocr.submit_photo(path);
    }

    /// Начало фото-скана: камера гаснет, прошлые правки и облачный разбор
    /// камеры к новому кадру не относятся.
    fn start_photo(&self) {
        self.stop_camera();
        self.photo_mode.store(true, Ordering::SeqCst);
        self.cloud_gen.fetch_add(1, Ordering::SeqCst);
        clear_cloud_best(&self.cloud_best);
        if let Some(ui) = self.ui.upgrade() {
            ui.set_scan_user_edited(false);
            ui.set_scan_has_result(false);
            // Фиксация относилась к кадру камеры: новое фото её снимает, иначе
            // поля молча не обновятся, а статус останется «Обрабатываю фото...».
            ui.set_scan_frozen(false);
            ui.set_scan_status("Обрабатываю фото...".into());
        }
    }
}

/// Фото — новый кадр: облачный разбор прошлой камеры к нему не относится и не
/// должен подмешиваться к результату фото.
fn clear_cloud_best(slot: &Mutex<Option<LabelParse>>) {
    if let Ok(mut s) = slot.lock() {
        *s = None;
    }
}

/// Что делать с разбором из облака: правка человека и фиксация важнее.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CloudApply {
    Skip,
    Fill,
    FillAndFreeze,
}

pub(crate) fn cloud_apply(frozen: bool, user_edited: bool, complete: bool) -> CloudApply {
    if frozen || user_edited {
        return CloudApply::Skip;
    }
    if complete {
        CloudApply::FillAndFreeze
    } else {
        CloudApply::Fill
    }
}

/// Поле из облака важнее локального: облако читает ту же этикетку точнее,
/// поэтому заполненные им поля не перезаписываются локальным разбором.
pub(crate) fn prefer_cloud(cloud: Option<&LabelParse>, local: &LabelParse) -> LabelParse {
    let Some(c) = cloud else {
        return local.clone();
    };
    let mut out = local.clone();
    if !c.name.is_empty() {
        out.name = c.name.clone();
    }
    if !c.color.is_empty() {
        out.color = c.color.clone();
    }
    if c.meters.is_some() {
        out.meters = c.meters;
    }
    out
}

/// Применить разбор из облака: заполнить поля, при полном наборе — зафиксировать.
fn apply_cloud(ui: &MainWindow, p: LabelParse) {
    let action = cloud_apply(
        ui.get_scan_frozen(),
        ui.get_scan_user_edited(),
        p.is_complete(),
    );
    if action == CloudApply::Skip {
        return;
    }
    if !p.name.is_empty() {
        ui.set_scan_name(p.name.clone().into());
    }
    if !p.color.is_empty() {
        ui.set_scan_color(p.color.clone().into());
    }
    if let Some(m) = p.meters {
        ui.set_scan_meters(neurocore::label::format_meters(m).into());
    }
    ui.set_scan_has_result(true);
    if action == CloudApply::FillAndFreeze {
        ui.set_scan_frozen(true);
        ui.set_scan_status(
            "Облако: прочитано, значения зафиксированы. Проверьте и подтвердите".into(),
        );
    } else {
        ui.set_scan_status(format!("Облако: {}", summary(&p)).into());
    }
}

/// Пора ли повторить подъём камеры после сбоя: не чаще раза в 5 с.
fn retry_after_failure(failed: bool, since: Option<Duration>) -> bool {
    failed && since.map(|d| d > Duration::from_secs(5)).unwrap_or(true)
}

fn apply_update(
    ui: &MainWindow,
    u: ScanUpdate,
    acc: &Arc<Mutex<ScanAccumulator>>,
    last_crop: &Arc<Mutex<Option<image::GrayImage>>>,
    cloud_best: &Arc<Mutex<Option<LabelParse>>>,
) {
    match u.source {
        ScanSource::Photo => {
            if let Some(p) = u.preview {
                ui.set_scan_preview(rgba_image(p));
            }
        }
        ScanSource::Camera => {}
    }
    if ui.get_scan_frozen() {
        return;
    }
    if let Some(err) = u.error {
        ui.set_scan_status(format!("Ошибка распознавания: {}", err).into());
        return;
    }
    if let Some(crop) = u.crop {
        if let Ok(mut slot) = last_crop.lock() {
            *slot = Some(crop);
        }
    }
    let has_any = !u.fields.name.is_empty()
        || !u.fields.color.is_empty()
        || u.fields.meters.is_some();
    if has_any {
        // Уверенность условная: полный набор полей считаем более надёжным кадром.
        let conf = if u.fields.is_complete() { 1.0 } else { 0.6 };
        if let Ok(mut a) = acc.lock() {
            a.push(&u.fields, conf);
        }
    }
    if ui.get_scan_user_edited() {
        // Правка пользователя важнее распознанного: поля и фиксацию не трогаем.
        if has_any {
            ui.set_scan_has_result(true);
        }
        return;
    }
    let (auto_frozen, mut best, support_txt, frames) = {
        let mut a = match acc.lock() {
            Ok(a) => a,
            Err(_) => return,
        };
        let auto_frozen = a.freeze_if_ready();
        let best = match a.frozen() {
            Some(f) => f.clone(),
            None => a.best(),
        };
        (auto_frozen, best, a.support().describe(), a.frames())
    };
    // Подтверждённые слова правят близкие опечатки (A17): порог частоты и
    // расстояние заданы в `dataset::Vocab::correct`.
    // Поле, прочитанное облаком, локальные кадры больше не перебивают.
    let cloud_now = cloud_best.lock().ok().and_then(|c| c.clone());
    best = prefer_cloud(cloud_now.as_ref(), &best);
    if crate::dataset::autotrain_enabled() {
        if let Some(fixed) = crate::dataset::correct(&best.name) {
            best.name = fixed;
        }
        if let Some(fixed) = crate::dataset::correct(&best.color) {
            best.color = fixed;
        }
    }
    if has_any || !support_txt.is_empty() {
        ui.set_scan_support(support_txt.into());
    }
    // Показываем не последний кадр, а накопленное лучшее значение по каждому полю.
    if !best.name.is_empty() {
        ui.set_scan_name(best.name.clone().into());
    }
    if !best.color.is_empty() {
        ui.set_scan_color(best.color.clone().into());
    }
    if let Some(m) = best.meters {
        ui.set_scan_meters(neurocore::label::format_meters(m).into());
    }
    if !(best.name.is_empty() && best.color.is_empty() && best.meters.is_none()) {
        ui.set_scan_has_result(true);
    }
    let prefix = match u.source {
        ScanSource::Camera => "",
        ScanSource::Photo => "Фото: ",
    };
    let cloud_mark = if u.cloud { " · перечитано облаком" } else { "" };
    let status = if auto_frozen {
        ui.set_scan_frozen(true);
        format!(
            "{}Все поля распознаны — значения зафиксированы ({} кадров). Проверьте и подтвердите.",
            prefix, frames
        )
    } else if best.name.is_empty() && best.color.is_empty() && best.meters.is_none() {
        if u.source == ScanSource::Photo {
            "На фото не удалось найти параметры этикетки. Попробуйте другое фото или введите вручную"
                .to_string()
        } else {
            "Наведите камеру на этикетку...".to_string()
        }
    } else {
        format!(
            "{}Накоплено ({} кадров, {} мс): {} — дополните пустые поля или нажмите «Зафиксировать»{}",
            prefix,
            frames,
            u.elapsed_ms,
            summary(&best),
            cloud_mark
        )
    };
    ui.set_scan_status(with_slow_mark(status, u.slow).into());
}

/// Приписка о пропуске кадров (A32). Показывается при любом статусе: человек
/// должен знать, почему камера «задумалась», а не гадать.
pub(crate) fn with_slow_mark(status: String, slow: bool) -> String {
    if slow {
        format!("{status} · распознавание медленное: камера пропускает кадры 5 с")
    } else {
        status
    }
}

pub fn photo_rows() -> (Vec<TextRow>, String, bool) {
    let granted = crate::android_glue::images_granted();
    let items = crate::photo::list_recent_photos(80);
    let rows: Vec<TextRow> = items
        .iter()
        .map(|p| TextRow {
            id: p.path.to_string_lossy().to_string().into(),
            title: p.title.clone().into(),
            subtitle: p.subtitle.clone().into(),
        })
        .collect();
    let info = if rows.is_empty() {
        if cfg!(target_os = "android") && !granted {
            "Нужно разрешение на доступ к фото. Разрешите его и нажмите «Обновить»".to_string()
        } else {
            "Фото не найдены в DCIM, Pictures, Download и др.".to_string()
        }
    } else {
        format!("Найдено фото: {} (сначала новые)", rows.len())
    };
    (rows, info, granted)
}

#[cfg(test)]
mod slow_mark_tests {
    use super::with_slow_mark;

    #[test]
    fn slow_mark_is_added_and_absent_when_fast() {
        let fast = with_slow_mark("Накоплено (3 кадра, 120 мс)".to_string(), false);
        assert!(!fast.contains("пропускает"), "быстрый кадр без приписки");
        let slow = with_slow_mark("Накоплено (3 кадра, 7400 мс)".to_string(), true);
        assert!(slow.starts_with("Накоплено"), "статус сохраняется");
        assert!(slow.contains("камера пропускает кадры 5 с"), "нет предупреждения: {slow}");
    }

    #[test]
    fn slow_mark_also_shown_on_empty_result() {
        let s = with_slow_mark("Наведите камеру на этикетку...".to_string(), true);
        assert!(s.contains("Наведите камеру"), "подсказка не потеряна");
        assert!(s.contains("пропускает"), "предупреждение потеряно");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(name: &str, color: &str, meters: Option<f64>) -> LabelParse {
        LabelParse {
            name: name.to_string(),
            color: color.to_string(),
            meters,
            raw: Vec::new(),
        }
    }

    #[test]
    fn cloud_fills_only_when_person_did_not_edit() {
        assert_eq!(cloud_apply(false, false, false), CloudApply::Fill);
        assert_eq!(cloud_apply(false, false, true), CloudApply::FillAndFreeze);
        assert_eq!(
            cloud_apply(false, true, true),
            CloudApply::Skip,
            "правка человека важнее облака"
        );
        assert_eq!(
            cloud_apply(true, false, true),
            CloudApply::Skip,
            "зафиксированные значения не трогаем"
        );
    }

    #[test]
    fn cloud_fields_win_over_local() {
        let cloud = parse("Футер", "синий", Some(50.0));
        let local = parse("Футе", "сини", Some(40.0));
        let out = prefer_cloud(Some(&cloud), &local);
        assert_eq!(out.name, "Футер", "облако читает точнее");
        assert_eq!(out.color, "синий");
        assert_eq!(out.meters, Some(50.0), "метраж облака важнее");
    }

    #[test]
    fn cloud_empty_fields_do_not_erase_local() {
        let cloud = parse("", "", None);
        let local = parse("Футер", "синий", Some(50.0));
        let out = prefer_cloud(Some(&cloud), &local);
        assert_eq!(out.name, "Футер");
        assert_eq!(out.color, "синий");
        assert_eq!(out.meters, Some(50.0));
    }

    #[test]
    fn no_cloud_keeps_local_result() {
        let local = parse("Футер", "синий", Some(50.0));
        assert_eq!(prefer_cloud(None, &local), local);
    }

    /// Облако отправляется из потока камеры: иначе кадры в облако не уходят
    /// вовсе, и «облако приоритетом» остаётся только на словах.
    #[test]
    fn camera_frames_go_to_cloud_in_background() {
        let src = include_str!("scanner.rs");
        let frame = src.find("on_ocr_frame").expect("обработчик кадра камеры");
        let call = src.find("cloud_ocr::begin_auto()").expect("нет авто-отправки в облако");
        let local = src.find("ocr_prev.submit_camera").expect("локальный OCR");
        assert!(frame < call, "авто-облако должно быть в обработчике кадра");
        assert!(
            call < local,
            "облако уходит в свой поток до локального OCR, иначе кадр ждёт ответ"
        );
    }

    /// Разбор из облака важнее локального: `apply_update` обязан его подмешивать.
    #[test]
    fn photo_start_clears_cloud_result() {
        use crate::test_util::body_of;
        let src = include_str!("scanner.rs");
        let start = body_of(src, "fn start_photo(&self) {");
        assert!(
            start.contains("clear_cloud_best("),
            "фото начинается со старым облачным разбором камеры"
        );
        assert!(
            start.contains("photo_mode.store(true"),
            "режим фото не включается"
        );
        assert!(
            start.contains("set_scan_frozen(false)"),
            "фото после фиксации камеры молча не применяется"
        );
        assert!(
            start.contains("cloud_gen.fetch_add(1"),
            "ответ облака прошлого скана попадёт в фото"
        );
        let enter = body_of(src, "pub fn enter(&self) {");
        assert!(
            enter.contains("set_scan_frozen(false)"),
            "вход на сканер оставляет фиксацию прошлого скана"
        );
        assert!(
            enter.contains("cloud_gen.fetch_add(1"),
            "вход на сканер не отсекает ответы прошлого скана"
        );
        let photo = body_of(src, "pub fn process_photo(&self, path: PathBuf) {");
        assert!(
            photo.contains("self.start_photo()"),
            "process_photo обходит начало фото-скана"
        );
    }

    #[test]
    fn cloud_result_of_previous_scan_is_dropped() {
        use crate::test_util::body_of;
        assert!(cloud_result_is_current(3, 3), "ответ текущего скана применяем");
        assert!(!cloud_result_is_current(3, 4), "ответ прошлого скана отбрасываем");
        let src = include_str!("scanner.rs");
        let thread = body_of(src, "if crate::cloud_ocr::begin_auto() {");
        assert!(
            thread.contains("cloud_result_is_current("),
            "поток облака пишет в чужой скан"
        );
    }

    #[test]
    fn photo_drops_cloud_result_of_previous_camera() {
        let slot = Mutex::new(Some(parse("лён", "белый", Some(12.5))));
        clear_cloud_best(&slot);
        assert!(slot.lock().unwrap().is_none(), "старый облачный разбор остался");
    }

    #[test]
    fn local_updates_keep_cloud_fields() {
        let src = include_str!("scanner.rs");
        let upd = src.find("fn apply_update(").expect("применение кадра");
        let block = &src[upd..upd + 3000.min(src.len() - upd)];
        assert!(
            block.contains("prefer_cloud("),
            "локальные кадры перебивают облачные поля"
        );
    }

    #[test]
    fn failed_camera_retries_after_pause() {
        assert!(!retry_after_failure(false, None), "без сбоя повтор не нужен");
        assert!(!retry_after_failure(true, Some(Duration::from_secs(2))), "рано повторять");
        assert!(retry_after_failure(true, Some(Duration::from_secs(6))), "через 5 с пора");
        assert!(retry_after_failure(true, None), "первый сбой повторяем сразу");
    }
}
