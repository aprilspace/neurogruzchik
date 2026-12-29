//! Непрерывный захват камеры (Android Camera2 NDK через camera-rs).
//! Кадры идут в предпросмотр и в OCR-поток, пока открыт экран сканера.

#![cfg(target_os = "android")]

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use camera::blocking::CameraSystem;
use camera::{
    CameraErrorKind, CameraFacing, CaptureRequest, ConversionRequest, DeviceSelector, FrameRate,
    RgbConverter, SubscriptionOptions,
};

use crate::image_ops::{downscale_rgba, rotate_rgb, rotate_rgba};

pub struct CameraCallbacks {
    pub on_preview: Box<dyn Fn(Vec<u8>, u32, u32) + Send>,
    pub on_ocr_frame: Box<dyn Fn(Vec<u8>, u32, u32) + Send>,
    pub on_status: Box<dyn Fn(String) + Send>,
}

fn friendly_err(e: &camera::CameraError) -> String {
    match e.kind() {
        CameraErrorKind::PermissionDenied | CameraErrorKind::PermissionRequired => {
            "Нет разрешения на камеру. Разрешите доступ в настройках или нажмите «Разрешить»".to_string()
        }
        CameraErrorKind::DeviceNotFound => "Камера не найдена на устройстве".to_string(),
        CameraErrorKind::DeviceBusy => "Камера занята другим приложением".to_string(),
        _ => format!("Камера: {} ({})", e, e.code()),
    }
}

pub fn spawn_camera_thread(
    stop: Arc<AtomicBool>,
    running: Arc<AtomicBool>,
    rotation: Arc<AtomicU32>,
    cb: CameraCallbacks,
) {
    running.store(true, Ordering::SeqCst);
    let _ = std::thread::Builder::new()
        .name("ng-camera".to_string())
        .spawn(move || {
            if let Err(msg) = run_camera(&stop, &rotation, &cb) {
                (cb.on_status)(msg);
            }
            running.store(false, Ordering::SeqCst);
        });
}

fn run_camera(
    stop: &AtomicBool,
    rotation: &AtomicU32,
    cb: &CameraCallbacks,
) -> Result<(), String> {
    let system = CameraSystem::new();
    let mut device = match system.open(DeviceSelector::Facing(CameraFacing::Back)) {
        Ok(d) => d,
        Err(_) => system.open(DeviceSelector::Default).map_err(|e| friendly_err(&e))?,
    };
    let req = CaptureRequest::builder()
        .preferred_resolution(1280, 720)
        .preferred_frame_rate(FrameRate::new(30, 1).map_err(|e| friendly_err(&e))?)
        .startup_timeout(Duration::from_secs(8))
        .build()
        .map_err(|e| friendly_err(&e))?;
    let session = device.start(req).map_err(|e| friendly_err(&e))?;
    let fps = FrameRate::new(15, 1).map_err(|e| friendly_err(&e))?;
    let mut rx = session
        .subscribe(SubscriptionOptions::latest().max_rate(fps))
        .map_err(|e| friendly_err(&e))?;
    (cb.on_status)("Камера запущена".to_string());

    let mut converter = RgbConverter::new();
    let mut rgb_buf: Vec<u8> = Vec::new();
    let mut last_preview = Instant::now()
        .checked_sub(Duration::from_secs(1))
        .unwrap_or_else(Instant::now);
    let mut last_ocr = Instant::now()
        .checked_sub(Duration::from_secs(2))
        .unwrap_or_else(Instant::now);
    let mut consecutive_timeouts = 0u32;

    while !stop.load(Ordering::SeqCst) {
        let frame = match rx.next_timeout(Duration::from_millis(300)) {
            Ok(f) => {
                consecutive_timeouts = 0;
                f
            }
            Err(e) if e.kind() == CameraErrorKind::Timeout => {
                consecutive_timeouts += 1;
                if consecutive_timeouts > 40 {
                    return Err("Камера не отдаёт кадры (таймаут)".to_string());
                }
                continue;
            }
            Err(e) => return Err(friendly_err(&e)),
        };
        let (w, h) = {
            let lay = frame.layout();
            (lay.width, lay.height)
        };
        if w == 0 || h == 0 {
            continue;
        }
        let conv_req = ConversionRequest::new(w, h).map_err(|e| friendly_err(&e))?;
        let need = conv_req.output_len().map_err(|e| friendly_err(&e))?;
        if rgb_buf.len() != need {
            rgb_buf.resize(need, 0);
        }
        if let Err(e) = converter.convert_into(frame.as_ref(), conv_req, &mut rgb_buf) {
            // Битую конверсию пропускаем, камера продолжает работать.
            let _ = e;
            continue;
        }

        let rot = rotation.load(Ordering::SeqCst);
        let now = Instant::now();
        let need_preview = now.duration_since(last_preview) >= Duration::from_millis(110);
        let need_ocr = now.duration_since(last_ocr) >= Duration::from_millis(900);
        if !need_preview && !need_ocr {
            continue;
        }
        // При повороте 0° кадр уходит в OCR без копии. Буфер забираем только когда кадр
        // действительно нужен распознавателю: иначе превью-кадры (9 раз в секунду)
        // заново выделяли бы 2,7 МБ (этап A, A27; замечание QA n1).
        let mut owned: Option<Vec<u8>> = None;
        let (rw, rh) = if rot % 360 == 0 {
            if need_ocr {
                owned = Some(std::mem::take(&mut rgb_buf));
            }
            (w, h)
        } else {
            let (v, rw, rh) = rotate_rgb(&rgb_buf, w, h, rot);
            owned = Some(v);
            (rw, rh)
        };
        let rot_rgb: &[u8] = owned.as_deref().unwrap_or(&rgb_buf);
        if need_preview {
            last_preview = now;
            // Человеку показываем кадр так, как его видит OCR: ориентацию выбирает программа.
            let upright = crate::ocr::preferred_rotation() % 360;
            let (rgba, pw, ph) = downscale_rgba(rot_rgb, rw, rh, 480);
            let (rgba, pw, ph) = if upright == 0 {
                (rgba, pw, ph)
            } else {
                rotate_rgba(&rgba, pw, ph, upright)
            };
            (cb.on_preview)(rgba, pw, ph);
        }
        if need_ocr {
            last_ocr = now;
            let frame = match owned {
                Some(v) => v,
                // Поворот 0°, но буфер уже израсходован превью-ветвью — единственный
                // случай, когда копия неизбежна.
                None => rgb_buf.clone(),
            };
            (cb.on_ocr_frame)(frame, rw, rh);
        }
    }
    let _ = session.close();
    Ok(())
}
