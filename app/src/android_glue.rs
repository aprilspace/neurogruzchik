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

    /// Вернуть приложение на передний план: после возврата из браузера человек
    /// должен увидеть «Нейрогрузчик», а не вкладку Chrome с нашей страницей.
    pub fn bring_to_front() {
        let Some(app) = app() else { return };
        app.clone().run_on_java_main_thread(Box::new(move || {
            let Ok(vm) = (unsafe { JavaVM::from_raw(app.vm_as_ptr() as *mut jni::sys::JavaVM) }) else {
                return;
            };
            let Ok(mut guard) = vm.attach_current_thread() else { return };
            let env = &mut *guard;
            let _: jni::errors::Result<()> = (|| {
                let act = unsafe { JObject::from_raw(app.activity_as_ptr() as jni::sys::jobject) };
                let pkg = env
                    .call_method(&act, "getPackageName", "()Ljava/lang/String;", &[])?
                    .l()?;
                let pm = env
                    .call_method(&act, "getPackageManager", "()Landroid/content/pm/PackageManager;", &[])?
                    .l()?;
                let intent = env
                    .call_method(
                        &pm,
                        "getLaunchIntentForPackage",
                        "(Ljava/lang/String;)Landroid/content/Intent;",
                        &[JValue::Object(&pkg)],
                    )?
                    .l()?;
                if !intent.is_null() {
                    // 0x10000000 = NEW_TASK, 0x20000000 = REORDER_TO_FRONT.
                    env.call_method(
                        &intent,
                        "addFlags",
                        "(I)Landroid/content/Intent;",
                        &[JValue::Int(0x3000_0000)],
                    )?;
                    env.call_method(
                        &act,
                        "startActivity",
                        "(Landroid/content/Intent;)V",
                        &[JValue::Object(&intent)],
                    )?;
                }
                std::mem::forget(act);
                Ok(())
            })();
        }));
    }

    /// Вход через аккаунт, который уже добавлен на телефоне: тонкая обёртка
    /// над `google_account_token` для обновления часового токена.
    pub fn google_silent_token(scope: &str) -> Result<String, String> {
        match google_account_token(scope) {
            AccountToken::Token(t) => Ok(t),
            AccountToken::Consent => Err("Google просит подтвердить доступ".to_string()),
            AccountToken::Failed(e) => Err(e),
        }
    }

    /// Чем кончилась попытка взять токен у аккаунта телефона.
    pub enum AccountToken {
        /// Токен получен: браузер не нужен.
        Token(String),
        /// Google показал своё окно согласия: после возврата в приложение
        /// попытку надо повторить, токен выдадут без браузера.
        Consent,
        /// Аккаунта нет, Play Services нет или Google отказал.
        Failed(String),
    }

    fn first_google_account(
        env: &mut jni::JNIEnv<'_>,
        act: &JObject<'_>,
    ) -> Result<jni::objects::GlobalRef, String> {
        let svc_name = env.new_string("account").map_err(|e| e.to_string())?;
        let svc = env
            .call_method(act, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[JValue::Object(&svc_name)])
            .and_then(|v| v.l())
            .map_err(|e| format!("нет менеджера аккаунтов: {e}"))?;
        if svc.is_null() {
            return Err("нет системного менеджера аккаунтов".to_string());
        }
        let gtype = env.new_string("com.google").map_err(|e| e.to_string())?;
        let accs = env
            .call_method(
                &svc,
                "getAccountsByType",
                "(Ljava/lang/String;)[Landroid/accounts/Account;",
                &[JValue::Object(&gtype)],
            )
            .and_then(|v| v.l())
            .map_err(|e| format!("аккаунты не получены: {e}"))?;
        let arr = JObjectArray::from(accs);
        let len = env.get_array_length(&arr).map_err(|e| e.to_string())?;
        if len == 0 {
            return Err("на телефоне нет аккаунта Google".to_string());
        }
        let acc = env.get_object_array_element(&arr, 0).map_err(|e| e.to_string())?;
        // Локальная ссылка живёт до конца вызова JNI: наружу отдаём глобальную.
        let g = env.new_global_ref(&acc).map_err(|e| e.to_string())?;
        env.delete_local_ref(acc).ok();
        Ok(g)
    }

    /// Показать окно согласия Google, которое пришло в исключении.
    fn launch_consent(app: &AndroidApp, intent: jni::objects::GlobalRef) {
        let app = app.clone();
        app.clone().run_on_java_main_thread(Box::new(move || {
            let Ok(vm) = (unsafe { JavaVM::from_raw(app.vm_as_ptr() as *mut jni::sys::JavaVM) }) else {
                return;
            };
            let Ok(mut guard) = vm.attach_current_thread() else { return };
            let env = &mut *guard;
            let _: jni::errors::Result<()> = (|| {
                let act = unsafe { JObject::from_raw(app.activity_as_ptr() as jni::sys::jobject) };
                let obj = unsafe { JObject::from_raw(intent.as_obj().as_raw()) };
                let res = env.call_method(&act, "startActivity", "(Landroid/content/Intent;)V", &[JValue::Object(&obj)]);
                std::mem::forget(act);
                std::mem::forget(obj);
                res?;
                Ok(())
            })();
            drop(intent);
        }));
    }

    /// Токен через Play Services. `Consent` — Google показал окно согласия,
    /// после возврата в приложение вызов надо повторить.
    fn gms_token(app: &AndroidApp, env: &mut jni::JNIEnv<'_>, acc: &JObject<'_>, scope: &str) -> AccountToken {
        let act = unsafe { JObject::from_raw(app.activity_as_ptr() as jni::sys::jobject) };
        let scope_s = match env.new_string(scope) {
            Ok(s) => s,
            Err(e) => return AccountToken::Failed(e.to_string()),
        };
        let res = env.call_static_method(
            "com/google/android/gms/auth/GoogleAuthUtil",
            "getToken",
            "(Landroid/content/Context;Landroid/accounts/Account;Ljava/lang/String;)Ljava/lang/String;",
            &[JValue::Object(&act), JValue::Object(acc), JValue::Object(&scope_s)],
        );
        std::mem::forget(act);
        match res {
            Ok(v) => match v.l() {
                Ok(o) if !o.is_null() => match env.get_string(&JString::from(o)) {
                    Ok(s) => {
                        let s: String = s.into();
                        if s.trim().is_empty() {
                            AccountToken::Failed("Google вернул пустой токен".to_string())
                        } else {
                            AccountToken::Token(s)
                        }
                    }
                    Err(e) => AccountToken::Failed(e.to_string()),
                },
                _ => AccountToken::Failed("Google не выдал токен".to_string()),
            },
            Err(_) => {
                // Исключение: согласие человека либо отсутствие Play Services.
                let thr = env.exception_occurred().ok();
                let _ = env.exception_clear();
                let Some(thr) = thr else {
                    return AccountToken::Failed("Play Services недоступны".to_string());
                };
                let consent = env
                    .is_instance_of(&thr, "com/google/android/gms/auth/UserRecoverableAuthException")
                    .unwrap_or(false);
                if !consent {
                    let _ = env.exception_clear();
                    return AccountToken::Failed("Play Services недоступны".to_string());
                }
                let intent = env
                    .call_method(&thr, "getIntent", "()Landroid/content/Intent;", &[])
                    .and_then(|v| v.l());
                match intent {
                    Ok(i) if !i.is_null() => match env.new_global_ref(&i) {
                        Ok(g) => {
                            launch_consent(app, g);
                            AccountToken::Consent
                        }
                        Err(e) => AccountToken::Failed(e.to_string()),
                    },
                    _ => {
                        let _ = env.exception_clear();
                        AccountToken::Failed("окно согласия Google не открылось".to_string())
                    }
                }
            }
        }
    }

    /// Токен аккаунта телефона: Play Services (с окном согласия) либо, если их
    /// нет, старый путь через AccountManager. Браузер не нужен.
    pub fn google_account_token(scope: &str) -> AccountToken {
        let Some(app) = app() else {
            return AccountToken::Failed("нет Android-окружения".to_string());
        };
        let Ok(vm) = (unsafe { JavaVM::from_raw(app.vm_as_ptr() as *mut jni::sys::JavaVM) }) else {
            return AccountToken::Failed("нет потока JNI".to_string());
        };
        let Ok(mut guard) = vm.attach_current_thread() else {
            return AccountToken::Failed("нет потока JNI".to_string());
        };
        let env = &mut *guard;
        let act = unsafe { JObject::from_raw(app.activity_as_ptr() as jni::sys::jobject) };
        let acc = first_google_account(env, &act);
        std::mem::forget(act);
        let acc = match acc {
            Ok(a) => a,
            Err(e) => return AccountToken::Failed(e),
        };
        let first = gms_token(&app, env, acc.as_obj(), scope);
        if matches!(first, AccountToken::Failed(_)) {
            // Play Services нет: остаётся старый путь AccountManager.
            if let Ok(token) = blocking_account_token(env, &app, acc.as_obj(), scope) {
                return AccountToken::Token(token);
            }
        }
        first
    }

    fn blocking_account_token(
        env: &mut jni::JNIEnv<'_>,
        app: &AndroidApp,
        acc: &JObject<'_>,
        scope: &str,
    ) -> Result<String, String> {
        let act = unsafe { JObject::from_raw(app.activity_as_ptr() as jni::sys::jobject) };
        let svc_name = env.new_string("account").map_err(|e| e.to_string())?;
        let svc = env
            .call_method(&act, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[JValue::Object(&svc_name)])
            .and_then(|v| v.l())
            .map_err(|e| e.to_string())?;
        std::mem::forget(act);
        let token_type = env.new_string(format!("oauth2:{scope}")).map_err(|e| e.to_string())?;
        let token = env
            .call_method(
                &svc,
                "blockingGetAuthToken",
                "(Landroid/accounts/Account;Ljava/lang/String;Z)Ljava/lang/String;",
                &[JValue::Object(acc), JValue::Object(&token_type), JValue::Bool(1)],
            )
            .and_then(|v| v.l());
        match token {
            Ok(t) if !t.is_null() => {
                let s: String = env
                    .get_string(&JString::from(t))
                    .map_err(|e| e.to_string())?
                    .into();
                if s.trim().is_empty() {
                    Err("Google вернул пустой токен".to_string())
                } else {
                    Ok(s)
                }
            }
            _ => {
                let _ = env.exception_clear();
                Err("аккаунт телефона не дал токен".to_string())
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
    pub enum AccountToken {
        Token(String),
        Consent,
        Failed(String),
    }

    pub fn google_account_token(_scope: &str) -> AccountToken {
        AccountToken::Failed("вход через аккаунт телефона доступен только на Android".to_string())
    }

    pub fn google_silent_token(_scope: &str) -> Result<String, String> {
        Err("вход через аккаунт телефона доступен только на Android".to_string())
    }

    /// На хосте окна приложения нет: возвращать нечего.
    pub fn bring_to_front() {}
    pub fn images_granted() -> bool {
        true
    }
    pub fn request_images() {}
}

#[cfg(not(target_os = "android"))]
pub use desktop::*;
