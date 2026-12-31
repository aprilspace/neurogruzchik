//! Android-специфика: runtime-разрешения через JNI (без Java/Kotlin-кода).

#[cfg(target_os = "android")]
mod imp {
    use std::sync::OnceLock;

    use jni::objects::{JObject, JObjectArray, JString, JValue};
    use jni::JavaVM;
    use slint::android::AndroidApp;

    static APP: OnceLock<AndroidApp> = OnceLock::new();

    pub fn set_app(app: AndroidApp) {
        let _ = APP.set(app);
    }

    pub fn app() -> Option<AndroidApp> {
        APP.get().cloned()
    }

    fn with_env<R>(app: &AndroidApp, f: impl for<'a> FnOnce(&mut jni::JNIEnv<'a>) -> jni::errors::Result<R>) -> Option<R> {
        let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr() as *mut jni::sys::JavaVM) }.ok()?;
        let mut guard = vm.attach_current_thread().ok()?;
        f(&mut guard).ok()
    }

    fn sdk_int(app: &AndroidApp) -> i32 {
        with_env(app, |env| {
            let v = env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?;
            v.i()
        })
        .unwrap_or(30)
    }

    pub fn has_permission(app: &AndroidApp, perm: &str) -> bool {
        let res = with_env(app, |env| {
            let act = unsafe { JObject::from_raw(app.activity_as_ptr() as jni::sys::jobject) };
            let name = env.new_string(perm)?;
            let r = env.call_method(
                &act,
                "checkSelfPermission",
                "(Ljava/lang/String;)I",
                &[JValue::Object(&name)],
            );
            std::mem::forget(act);
            let v = r?;
            v.i()
        });
        matches!(res, Some(0))
    }

    pub fn request_permissions(app: &AndroidApp, perms: &[&str]) {
        let app = app.clone();
        let perms: Vec<String> = perms.iter().map(|s| (*s).to_string()).collect();
        app.clone().run_on_java_main_thread(Box::new(move || {
            let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr() as *mut jni::sys::JavaVM) };
            let Ok(vm) = vm else { return };
            let Ok(mut guard) = vm.attach_current_thread() else { return };
            let res: jni::errors::Result<()> = (|| {
                let env = &mut *guard;
                let act = unsafe { JObject::from_raw(app.activity_as_ptr() as jni::sys::jobject) };
                let arr = env.new_object_array(
                    perms.len() as i32,
                    "java/lang/String",
                    JObject::null(),
                )?;
                for (i, p) in perms.iter().enumerate() {
                    let js = env.new_string(p)?;
                    env.set_object_array_element(&arr, i as i32, js)?;
                }
                let res = env.call_method(
                    &act,
                    "requestPermissions",
                    "([Ljava/lang/String;I)V",
                    &[JValue::Object(&arr), JValue::Int(1001)],
                );
                std::mem::forget(act);
                res?;
                Ok(())
            })();
            let _ = res;
        }));
    }

    pub fn camera_granted() -> bool {
        match app() {
            Some(a) => has_permission(&a, "android.permission.CAMERA"),
            None => false,
        }
    }

    pub fn request_camera() {
        if let Some(a) = app() {
            request_permissions(&a, &["android.permission.CAMERA"]);
        }
    }

    /// Открыть ссылку в браузере телефона (вход в Google, PLAN §4.1).
    pub fn open_url(url: &str) {
        let Some(app) = app() else { return };
        let url = url.to_string();
        app.clone().run_on_java_main_thread(Box::new(move || {
            let Ok(vm) = (unsafe { JavaVM::from_raw(app.vm_as_ptr() as *mut jni::sys::JavaVM) }) else {
                return;
            };
            let Ok(mut guard) = vm.attach_current_thread() else { return };
            let env = &mut *guard;
            let _: jni::errors::Result<()> = (|| {
                let act = unsafe { JObject::from_raw(app.activity_as_ptr() as jni::sys::jobject) };
                let action = env.new_string("android.intent.action.VIEW")?;
                let data = env.new_string(&url)?;
                let uri = env.call_static_method(
                    "android/net/Uri",
                    "parse",
                    "(Ljava/lang/String;)Landroid/net/Uri;",
                    &[JValue::Object(&data)],
                )?;
                let intent = env.new_object(
                    "android/content/Intent",
                    "(Ljava/lang/String;Landroid/net/Uri;)V",
                    &[JValue::Object(&action), JValue::Object(&uri.l()?)],
                )?;
                let r = env.call_method(
                    &act,
                    "startActivity",
                    "(Landroid/content/Intent;)V",
                    &[JValue::Object(&intent)],
                );
                std::mem::forget(act);
                r?;
                Ok(())
            })();
        }));
    }

    /// Вход через аккаунт, который уже добавлен на телефоне.
    ///
    /// Список аккаунтов и токен берутся у системного `AccountManager`, без
    /// Play Services и без браузера: пользователь ничего не вводит, если аккаунт
    /// уже есть. Токен живёт около часа; постоянного refresh-токена этот путь
    /// не даёт, поэтому при ошибке вызывающий открывает браузер.
    pub fn google_silent_token(scope: &str) -> Result<String, String> {
        let Some(app) = app() else {
            return Err("нет Android-контекста".to_string());
        };
        let Ok(vm) = (unsafe { JavaVM::from_raw(app.vm_as_ptr() as *mut jni::sys::JavaVM) }) else {
            return Err("нет виртуальной машины Java".to_string());
        };
        let Ok(mut guard) = vm.attach_current_thread() else {
            return Err("нет потока JNI".to_string());
        };
        let env = &mut *guard;
        let out: jni::errors::Result<Result<String, String>> = (|| {
            let act = unsafe { JObject::from_raw(app.activity_as_ptr() as jni::sys::jobject) };
            let svc_name = env.new_string("account")?;
            let svc = env
                .call_method(
                    &act,
                    "getSystemService",
                    "(Ljava/lang/String;)Ljava/lang/Object;",
                    &[JValue::Object(&svc_name)],
                )?
                .l()?;
            if svc.is_null() {
                std::mem::forget(act);
                return Ok(Err("нет системного менеджера аккаунтов".to_string()));
            }
            let am = JObject::from(svc);
            let gtype = env.new_string("com.google")?;
            let accs = env
                .call_method(
                    &am,
                    "getAccountsByType",
                    "(Ljava/lang/String;)[Landroid/accounts/Account;",
                    &[JValue::Object(&gtype)],
                )?
                .l()?;
            let arr = JObjectArray::from(accs);
            if env.get_array_length(&arr)? == 0 {
                std::mem::forget(act);
                return Ok(Err("на телефоне нет аккаунта Google".to_string()));
            }
            let acc = env.get_object_array_element(&arr, 0)?;
            let token_type = env.new_string(format!("oauth2:{scope}"))?;
            let token = env
                .call_method(
                    &am,
                    "blockingGetAuthToken",
                    "(Landroid/accounts/Account;Ljava/lang/String;Z)Ljava/lang/String;",
                    &[
                        JValue::Object(&acc),
                        JValue::Object(&token_type),
                        JValue::Bool(1),
                    ],
                )?
                .l()?;
            std::mem::forget(act);
            if token.is_null() {
                return Ok(Err("Google не выдал токен для этого аккаунта".to_string()));
            }
            let s: String = env.get_string(&JString::from(token))?.into();
            if s.trim().is_empty() {
                return Ok(Err("Google вернул пустой токен".to_string()));
            }
            Ok(Ok(s))
        })();
        match out {
            Ok(r) => r,
            Err(e) => {
                let _ = env.exception_clear();
                Err(format!("ошибка Android: {e}"))
            }
        }
    }

    pub fn images_granted() -> bool {
        match app() {
            Some(a) => {
                if sdk_int(&a) >= 33 {
                    has_permission(&a, "android.permission.READ_MEDIA_IMAGES")
                } else {
                    has_permission(&a, "android.permission.READ_EXTERNAL_STORAGE")
                }
            }
            None => false,
        }
    }

    pub fn request_images() {
        if let Some(a) = app() {
            if sdk_int(&a) >= 33 {
                request_permissions(&a, &["android.permission.READ_MEDIA_IMAGES"]);
            } else {
                request_permissions(&a, &["android.permission.READ_EXTERNAL_STORAGE"]);
            }
        }
    }
}

#[cfg(target_os = "android")]
pub use imp::*;

#[cfg(not(target_os = "android"))]
mod desktop {
    pub fn app() -> Option<()> {
        None
    }
    pub fn camera_granted() -> bool {
        false
    }
    pub fn request_camera() {}
    pub fn open_url(url: &str) {
        eprintln!("ссылка для входа: {url}");
    }
    pub fn google_silent_token(_scope: &str) -> Result<String, String> {
        Err("вход через аккаунт телефона доступен только на Android".to_string())
    }
    pub fn images_granted() -> bool {
        true
    }
    pub fn request_images() {}
}

#[cfg(not(target_os = "android"))]
pub use desktop::*;
