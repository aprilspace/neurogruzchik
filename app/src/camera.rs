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

pub struct CameraCallbacks {
    pub on_preview: Box<dyn Fn(Vec<u8>, u32, u32) + Send>,
    pub on_ocr_frame: Box<dyn Fn(Vec<u8>, u32, u32) + Send>,
    pub on_status: Box<dyn Fn(String) + Send>,
}

/// Поворот RGB-буфера по часовой стрелке на 0/90/180/270 градусов.
pub fn rotate_rgb(rgb: &[u8], w: u32, h: u32, deg: u32) -> (Vec<u8>, u32, u32) {
    let deg = deg % 360;
    let (wu, hu) = (w as usize, h as usize);
    match deg {
        90 | 270 => {
            let (nw, nh) = (h, w);
            let mut out = vec![0u8; nw as usize * nh as usize * 3];
            for ny in 0..nh as usize {
                for nx in 0..nw as usize {
                    let (sx, sy) = if deg == 90 {
                        (ny, hu - 1 - nx)
                    } else {
                        (wu - 1 - ny, nx)
                    };
                    let si = (sy * wu + sx) * 3;
                    let di = (ny * nw as usize + nx) * 3;
                    out[di..di + 3].copy_from_slice(&rgb[si..si + 3]);
                }
            }
            (out, nw, nh)
        }
        180 => {
            let mut out = vec![0u8; rgb.len()];
            for ny in 0..hu {
                for nx in 0..wu {
                    let sx = wu - 1 - nx;
                    let sy = hu - 1 - ny;
                    let si = (sy * wu + sx) * 3;
                    let di = (ny * wu + nx) * 3;
                    out[di..di + 3].copy_from_slice(&rgb[si..si + 3]);
                }
            }
            (out, w, h)
        }
        _ => (rgb.to_vec(), w, h),
    }
}

/// Уменьшить RGB до ширины не больше max_w и упаковать в RGBA для Slint.
pub fn downscale_rgba(rgb: &[u8], w: u32, h: u32, max_w: u32) -> (Vec<u8>, u32, u32) {
    let step = ((w + max_w - 1) / max_w).max(1);
    let ow = (w / step).max(1);
    let oh = (h / step).max(1);
    let mut out = vec![0u8; (ow * oh * 4) as usize];
    for y in 0..oh {
        let sy = (y * step).min(h - 1) as usize;
        for x in 0..ow {
            let sx = (x * step).min(w - 1) as usize;
            let si = (sy * w as usize + sx) * 3;
            let di = ((y * ow + x) * 4) as usize;
            out[di] = rgb[si];
            out[di + 1] = rgb[si + 1];
            out[di + 2] = rgb[si + 2];
            out[di + 3] = 255;
        }
    }
    (out, ow, oh)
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
        let (rot_rgb, rw, rh) = rotate_rgb(&rgb_buf, w, h, rot);
        if need_preview {
            last_preview = now;
            let (rgba, pw, ph) = downscale_rgba(&rot_rgb, rw, rh, 480);
            (cb.on_preview)(rgba, pw, ph);
        }
        if need_ocr {
            last_ocr = now;
            (cb.on_ocr_frame)(rot_rgb, rw, rh);
        }
    }
    let _ = session.close();
    Ok(())
}
