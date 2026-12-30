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

use crate::image_ops::{downscale_rgba, rotate_rgb_into, rotate_rgba};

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
    // Буфер поворота переиспользуется между кадрами: при 90° камера поворачивает каждый
    // кадр превью, и аллокация на 2,76 МБ за кадр давала ~25 МБ/с мусора (этап A, A12).
    let mut rot_buf: Vec<u8> = Vec::new();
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
        // Нужен ли кадр вообще — решается ДО конверсии (A24): при 30 кадр/с,
        // превью 9 раз в секунду и OCR раз в 900 мс, больше половины кадров
        // не нужна: конверсия YUV→RGB (единственная работа на кадр в этом цикле) для них не делается.
        let rot = rotation.load(Ordering::SeqCst);
        let now = Instant::now();
        let need_preview = now.duration_since(last_preview) >= Duration::from_millis(110);
        let need_ocr = now.duration_since(last_ocr) >= Duration::from_millis(900);
        if !need_preview && !need_ocr {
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
        // Превью читает повёрнутый кадр на месте, OCR получает свою копию: так кадры
        // превью (9 раз в секунду) не выделяют память вообще, а платит только OCR
        // (раз в 900 мс) — этап A, A12 (остаток A27).
        // Кадр для OCR забирается сразу: превью читает его, пока владение ещё здесь.
        let (rw, rh, ocr_frame): (u32, u32, Option<Vec<u8>>) = if rot % 360 == 0 {
            // Поворот 0°: превью читает буфер конвертера, OCR забирает его себе.
            let taken = if need_ocr {
                Some(std::mem::take(&mut rgb_buf))
            } else {
                None
            };
            (w, h, taken)
        } else {
            let (rw, rh) = rotate_rgb_into(&rgb_buf, w, h, rot, &mut rot_buf);
            let copy = if need_ocr { Some(rot_buf.clone()) } else { None };
            (rw, rh, copy)
        };
        if need_preview {
            last_preview = now;
            // Человеку показываем кадр так, как его видит OCR: ориентацию выбирает программа.
            let upright = crate::ocr::preferred_rotation() % 360;
            let src: &[u8] = ocr_frame
                .as_deref()
                .unwrap_or(if rot % 360 == 0 { &rgb_buf } else { &rot_buf });
            let (rgba, pw, ph) = downscale_rgba(src, rw, rh, 480);
            let (rgba, pw, ph) = if upright == 0 {
                (rgba, pw, ph)
            } else {
                rotate_rgba(&rgba, pw, ph, upright)
            };
            (cb.on_preview)(rgba, pw, ph);
        }
        if need_ocr {
            last_ocr = now;
            // `need_ocr` обе ветки выше уже отработали, поэтому кадр есть всегда.
            if let Some(frame) = ocr_frame {
                (cb.on_ocr_frame)(frame, rw, rh);
            }
        }
    }
    let _ = session.close();
    Ok(())
}
