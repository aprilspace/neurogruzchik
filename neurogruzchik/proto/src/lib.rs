//! Минимальный прототип: Rust + Slint + Android NativeActivity.
//! Окно, текстовое поле (проверка русской экранной клавиатуры), кнопка, счётчик.

slint::slint! {
    #[edition = "1.19"]

    import { Button, LineEdit, VerticalBox, ScrollView } from "std-widgets.slint";

    export component MainWindow inherits Window {
        title: "Нейрогрузчик — прототип";
        background: #0F2A43;
        in-out property <int> counter: 0;

        ScrollView {
            x: root.safe-area-insets.left;
            y: root.safe-area-insets.top;
            width: root.width - root.safe-area-insets.left - root.safe-area-insets.right;
            height: root.height - root.safe-area-insets.top - root.safe-area-insets.bottom;

            VerticalBox {
                padding: 16px;
                spacing: 12px;

                Text {
                    text: "Нейрогрузчик — прототип";
                    font-size: 22px;
                    font-weight: 700;
                    color: #FFFFFF;
                    horizontal-alignment: center;
                }

                name := LineEdit {
                    placeholder-text: "Введите текст по-русски";
                }

                Text {
                    text: name.text.is-empty ? "Поле пустое" : "Вы ввели: " + name.text;
                    font-size: 16px;
                    color: #E6EEF8;
                    wrap: word-wrap;
                }

                Button {
                    text: "Нажато " + root.counter + " раз";
                    clicked => { root.counter += 1; }
                }

                Text {
                    text: "Нажимайте кнопку и проверьте русскую экранную клавиатуру";
                    font-size: 14px;
                    color: #A9C0D8;
                    wrap: word-wrap;
                }
            }
        }
    }
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "C" fn android_main(app: slint::android::AndroidApp) {
    slint::android::init(app).unwrap();
    MainWindow::new().unwrap().run().unwrap();
}
