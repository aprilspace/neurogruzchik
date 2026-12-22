//! Координатор сканера этикеток: камера + OCR-поток + обновление UI.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use slint::{Image, Rgba8Pixel, SharedPixelBuffer, Weak};

use crate::ocr::{spawn_ocr_worker, OcrHandle, RgbaFrame, ScanSource, ScanUpdate};
use crate::{MainWindow, TextRow};

struct CamState {
    stop: Option<Arc<AtomicBool>>,
    running: Option<Arc<AtomicBool>>,
    rotation: Arc<AtomicU32>,
    failed: bool,
    last_spawn: Option<Instant>,
}

#[derive(Clone)]
pub struct ScannerHub {
    ui: Weak<MainWindow>,
    ocr: OcrHandle,
    cam: Arc<Mutex<CamState>>,
    photo_mode: Arc<AtomicBool>,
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
        let ocr = spawn_ocr_worker(move |update: ScanUpdate| {
            let weak = ui_for_ocr.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    if ui.get_screen() != 12 {
                        return;
                    }
                    apply_update(&ui, update);
                }
            });
        });
        ScannerHub {
            ui,
            ocr,
            cam: Arc::new(Mutex::new(CamState {
                stop: None,
                running: None,
                rotation: Arc::new(AtomicU32::new(if cfg!(target_os = "android") { 90 } else { 0 })),
                failed: false,
                last_spawn: None,
            })),
            photo_mode: Arc::new(AtomicBool::new(false)),
        }
    }

    fn set_status(&self, msg: &str) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_scan_status(msg.into());
        }
    }

    /// Войти на экран сканера: сбросить поля и запустить камеру.
    pub fn enter(&self) {
        self.photo_mode.store(false, Ordering::SeqCst);
        if let Some(ui) = self.ui.upgrade() {
            ui.set_scan_name("".into());
            ui.set_scan_color("".into());
            ui.set_scan_meters("".into());
            ui.set_scan_user_edited(false);
            ui.set_scan_has_result(false);
            ui.set_scan_status("Наведите камеру на этикетку...".into());
        }
        self.start_camera(true);
    }

    pub fn leave(&self) {
        self.stop_camera();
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
        if screen != 12 {
            return;
        }
        if self.photo_mode.load(Ordering::SeqCst) {
            return;
        }
        let running = self
            .cam
            .lock()
            .map(|c| c.running.as_ref().map(|r| r.load(Ordering::SeqCst)).unwrap_or(false))
            .unwrap_or(false);
        if !running {
            self.start_camera(false);
        }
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
        let running_for_fail = running.clone();
        let stop_for_fail = stop.clone();

        let cb = CameraCallbacks {
            on_preview: Box::new(move |rgba, w, h| {
                let weak = ui_prev.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak.upgrade() {
                        if ui.get_screen() == 12 {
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
                        if ui.get_screen() == 12 {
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

    pub fn stop_camera(&self) {
        if let Ok(cam) = self.cam.lock() {
            if let Some(stop) = cam.stop.as_ref() {
                stop.store(true, Ordering::SeqCst);
            }
        }
    }

    /// Циклически повернуть камеру: 90 -> 180 -> 270 -> 0.
    pub fn rotate(&self) {
        let deg = {
            let cam = match self.cam.lock() {
                Ok(c) => c,
                Err(_) => return,
            };
            let cur = cam.rotation.load(Ordering::SeqCst);
            let next = (cur + 90) % 360;
            cam.rotation.store(next, Ordering::SeqCst);
            next
        };
        if self.photo_mode.load(Ordering::SeqCst) {
            self.set_status("Поворот применён к камере. Нажмите «Камера», чтобы вернуться к скану".into());
        } else {
            self.set_status(&format!("Поворот камеры: {}°", deg));
        }
    }

    pub fn rotation_degrees(&self) -> u32 {
        self.cam
            .lock()
            .map(|c| c.rotation.load(Ordering::SeqCst))
            .unwrap_or(0)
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
        self.stop_camera();
        self.photo_mode.store(true, Ordering::SeqCst);
        if let Some(ui) = self.ui.upgrade() {
            ui.set_scan_user_edited(false);
            ui.set_scan_has_result(false);
            ui.set_scan_status("Обрабатываю фото...".into());
        }
        self.ocr.submit_photo(path);
    }
}

fn apply_update(ui: &MainWindow, u: ScanUpdate) {
    match u.source {
        ScanSource::Photo => {
            if let Some(p) = u.preview {
                ui.set_scan_preview(rgba_image(p));
            }
        }
        ScanSource::Camera => {}
    }
    if let Some(err) = u.error {
        ui.set_scan_status(format!("Ошибка распознавания: {}", err).into());
        return;
    }
    let user_edited = ui.get_scan_user_edited();
    let has_any = !u.fields.name.is_empty() || !u.fields.color.is_empty() || u.fields.meters.is_some();
    if has_any {
        ui.set_scan_has_result(true);
    }
    if !user_edited {
        // Пока пользователь не начал править поля, показываем распознанное.
        if !u.fields.name.is_empty() {
            ui.set_scan_name(u.fields.name.clone().into());
        }
        if !u.fields.color.is_empty() {
            ui.set_scan_color(u.fields.color.clone().into());
        }
        if let Some(m) = u.fields.meters {
            ui.set_scan_meters(neurocore::label::format_meters(m).into());
        }
    }
    let s = summary(&u.fields);
    let prefix = match u.source {
        ScanSource::Camera => "",
        ScanSource::Photo => "Фото: ",
    };
    let status = if has_any {
        if u.fields.is_complete() {
            format!("{}Распознано: {} ({} мс)", prefix, s, u.elapsed_ms)
        } else if u.source == ScanSource::Photo {
            format!("{}Распознано частично: {} — дополните вручную", prefix, s)
        } else {
            format!("Сканирую... {}", s)
        }
    } else if u.source == ScanSource::Photo {
        "На фото не удалось найти параметры этикетки. Попробуйте другое фото или введите вручную".to_string()
    } else {
        "Наведите камеру на этикетку: держите её в кадре, распознавание идёт непрерывно".to_string()
    };
    let status = if user_edited && u.source == ScanSource::Camera && has_any {
        format!("{} (поля изменены вручную — автообновление приостановлено)", status)
    } else {
        status
    };
    ui.set_scan_status(status.into());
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
