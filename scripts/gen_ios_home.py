"""Одноразовый генератор блока iOS 27 для app/ui/app.slint (не запускается в сборке).

Держим в репозитории, чтобы правки сетки/плиток были воспроизводимы: меняешь TILES и
перегенерируешь блок между маркерами.
"""
from pathlib import Path

TILES = [
    ("Склад", 0, "#0A84FF"), ("Сканер", 1, "#30D158"), ("Задачи", 2, "#FF9F0A"), ("Маршрут", 3, "#BF5AF2"),
    ("Карта", 4, "#64D2FF"), ("Ролики", 8, "#FFD60A"), ("Камера", 5, "#FF453A"), ("Отчёты", 7, "#5E5CE6"),
    ("Настройки", 6, "#8E8E93"), ("Обучение", 2, "#0A84FF"), ("Облако", 4, "#64D2FF"), ("Журнал", 7, "#30D158"),
    ("Схема", 0, "#FF9F0A"), ("Метраж", 3, "#BF5AF2"), ("Помощь", 6, "#FF453A"), ("Инфо", 8, "#8E8E93"),
]

HEAD = r'''
// ===========================================================================
// iOS 27, главный экран (эталон владельца). Значения — docs/IOS27_STYLE.md
// §10, §17, §19: плитка 60.5, зазор 25.5, поле 27, шаг строк 95, подпись 11.5,
// карточка 153/r26, капсула поиска 77x33, док 92, кольцо-индикатор 134x5.
// ===========================================================================

component IosGlyph inherits Rectangle {
    in property <int> kind: 0;
    in property <color> accent: #0A84FF;
    width: 30px;
    height: 30px;
    background: transparent;

    // 0 — ящик
    if kind == 0 : Rectangle {
        x: (parent.width - 26px) / 2;
        y: (parent.height - 24px) / 2;
        width: 26px;
        height: 24px;
        border-radius: 5px;
        background: accent;
        Rectangle { width: 100%; height: 7px; border-radius: 5px; background: rgba(255, 255, 255, 0.30); }
    }
    // 1 — сканер: уголки
    if kind == 1 : Rectangle {
        background: transparent;
        x: (parent.width - 26px) / 2;
        y: (parent.height - 26px) / 2;
        width: 26px;
        height: 26px;
        Rectangle { x: 0; y: 0; width: 9px; height: 9px; border-radius: 2px; border-width: 2px; border-color: accent; }
        Rectangle { x: parent.width - 9px; y: 0; width: 9px; height: 9px; border-radius: 2px; border-width: 2px; border-color: accent; }
        Rectangle { x: 0; y: parent.height - 9px; width: 9px; height: 9px; border-radius: 2px; border-width: 2px; border-color: accent; }
        Rectangle { x: parent.width - 9px; y: parent.height - 9px; width: 9px; height: 9px; border-radius: 2px; border-width: 2px; border-color: accent; }
    }
    // 2 — список
    if kind == 2 : Rectangle {
        background: transparent;
        x: (parent.width - 22px) / 2;
        y: (parent.height - 20px) / 2;
        width: 22px;
        height: 20px;
        Rectangle { y: 0; width: 100%; height: 3px; border-radius: 1.5px; background: accent; }
        Rectangle { y: 8.5px; width: 100%; height: 3px; border-radius: 1.5px; background: accent; }
        Rectangle { y: 17px; width: 60%; height: 3px; border-radius: 1.5px; background: accent; }
    }
    // 3 — маршрут
    if kind == 3 : Rectangle {
        background: transparent;
        Path { commands: "M 5 6 L 21 22"; stroke: accent; stroke-width: 3px; }
        Rectangle { x: 6px; y: 3px; width: 9px; height: 9px; border-radius: 4.5px; background: accent; }
        Rectangle { x: parent.width - 15px; y: parent.height - 12px; width: 9px; height: 9px; border-radius: 4.5px; background: accent; }
    }
    // 4 — карта: четыре квадрата
    if kind == 4 : Rectangle {
        background: transparent;
        x: (parent.width - 24px) / 2;
        y: (parent.height - 24px) / 2;
        width: 24px;
        height: 24px;
        Rectangle { x: 0; y: 0; width: 10px; height: 10px; border-radius: 3px; background: accent; }
        Rectangle { x: 14px; y: 0; width: 10px; height: 10px; border-radius: 3px; background: rgba(255, 255, 255, 0.55); }
        Rectangle { x: 0; y: 14px; width: 10px; height: 10px; border-radius: 3px; background: rgba(255, 255, 255, 0.55); }
        Rectangle { x: 14px; y: 14px; width: 10px; height: 10px; border-radius: 3px; background: accent; }
    }
    // 5 — камера
    if kind == 5 : Rectangle {
        background: transparent;
        Rectangle {
            x: (parent.width - 26px) / 2;
            y: (parent.height - 22px) / 2;
            width: 26px;
            height: 22px;
            border-radius: 6px;
            background: rgba(255, 255, 255, 0.92);
            Rectangle { x: (parent.width - 12px) / 2; y: (parent.height - 12px) / 2; width: 12px; height: 12px; border-radius: 6px; background: accent; }
        }
    }
    // 6 — настройки: кольцо
    if kind == 6 : Rectangle {
        background: transparent;
        Rectangle {
            x: (parent.width - 24px) / 2;
            y: (parent.height - 24px) / 2;
            width: 24px;
            height: 24px;
            border-radius: 12px;
            border-width: 4px;
            border-color: accent;
            Rectangle { x: (parent.width - 6px) / 2; y: (parent.height - 6px) / 2; width: 6px; height: 6px; border-radius: 3px; background: accent; }
        }
    }
    // 7 — график
    if kind == 7 : Rectangle {
        background: transparent;
        x: (parent.width - 24px) / 2;
        y: (parent.height - 24px) / 2;
        width: 24px;
        height: 24px;
        Rectangle { x: 0; y: 14px; width: 5px; height: 10px; border-radius: 2px; background: accent; }
        Rectangle { x: 9.5px; y: 8px; width: 5px; height: 16px; border-radius: 2px; background: accent; }
        Rectangle { x: 19px; y: 2px; width: 5px; height: 22px; border-radius: 2px; background: rgba(255, 255, 255, 0.7); }
    }
    // 8 — рулоны
    if kind == 8 : Rectangle {
        background: transparent;
        Rectangle { x: (parent.width - 20px) / 2; y: 4px; width: 20px; height: 9px; border-radius: 4.5px; background: accent; }
        Rectangle { x: (parent.width - 20px) / 2; y: 17px; width: 20px; height: 9px; border-radius: 4.5px; background: rgba(255, 255, 255, 0.55); }
    }
}

component IosTile inherits Rectangle {
    in property <string> label: "";
    in property <int> glyph: 0;
    in property <color> accent: #0A84FF;
    callback clicked();
    width: 60.5px;
    height: 79px;
    background: transparent;

    VerticalLayout {
        spacing: 2px;
        tile := Rectangle {
            width: 60.5px;
            height: 60.5px;
            border-radius: 14.5px;
            clip: true;
            // плашка: верхний ободок #292929, интерьер #1F1F1F -> #0E0E0E, нижняя кромка #3C3C3E
            background: @linear-gradient(180deg, #2E2E2E 0%, #202020 1.6%, #161616 45%, #0E0E0E 96%, #3C3C3E 100%);
            IosGlyph {
                kind: root.glyph;
                accent: root.accent;
                x: (parent.width - self.width) / 2;
                y: (parent.height - self.height) / 2;
            }
        }
        Text {
            text: root.label;
            font-family: "Inter";
            font-size: 11.5px;
            font-weight: 500;
            color: #DAD9DD;
            horizontal-alignment: center;
            vertical-alignment: top;
            overflow: elide;
            width: 100%;
            height: 16.5px;
        }
    }
    touch := TouchArea {
        width: 100%;
        height: 100%;
        clicked => { root.clicked(); }
    }
    opacity: touch.pressed ? 0.62 : 1.0;
    animate opacity { duration: 110ms; easing: ease-out; }
}

component IosWidget inherits Rectangle {
    in property <int> kind: 0; // 0 — календарь, 1 — погода
    height: 153px;
    border-radius: 26px;
    clip: true;
    background: @linear-gradient(180deg, #1C1C1C 0%, #131313 60%, #0F0F0F 100%);
    Rectangle { width: 100%; height: 1px; background: rgba(255, 255, 255, 0.06); }

    if kind == 0 : VerticalLayout {
        padding: 14px;
        spacing: 0px;
        Text {
            text: "СРЕДА";
            font-family: "Inter";
            font-size: 12.5px;
            font-weight: 600;
            letter-spacing: 0.6px;
            color: #E15243;
        }
        Text {
            text: "30";
            font-family: "Inter";
            font-size: 62px;
            font-weight: 300;
            color: #FFFFFF;
            vertical-alignment: center;
        }
        Text {
            text: "Сегодня событий нет";
            font-family: "Inter";
            font-size: 15px;
            color: #807F83;
            wrap: word-wrap;
        }
    }
    if kind == 1 : Rectangle {
        background: @linear-gradient(180deg, #426CA6 0%, #5D87BE 55%, #7497C1 100%);
        VerticalLayout {
            padding: 14px;
            spacing: 0px;
            Text { text: "Москва"; font-family: "Inter"; font-size: 15px; font-weight: 600; color: rgba(255, 255, 255, 0.92); }
            Text { text: "+21°"; font-family: "Inter"; font-size: 44px; font-weight: 300; color: #FFFFFF; }
            Rectangle { vertical-stretch: 1; background: transparent; }
            Text { text: "Ясно"; font-family: "Inter"; font-size: 13px; color: rgba(255, 255, 255, 0.85); }
        }
    }
}

export component IosHome inherits Rectangle {
    callback open_app();
    background: @linear-gradient(180deg, #1A1B2B 0%, #12121C 42%, #0B0B11 100%);

    // ---- статус-бар ----
    Text {
        x: 30px; y: 12px; width: 110px; height: 22px;
        text: "16:54";
        font-family: "Inter"; font-size: 16.5px; font-weight: 600;
        color: #FFFFFF; vertical-alignment: center;
    }
    Rectangle {
        x: (parent.width - self.width) / 2; y: 14px;
        width: 89px; height: 34px; border-radius: 17px; background: #000000;
    }
    Rectangle {
        x: parent.width - 52px; y: 22px;
        width: 24px; height: 11.5px; border-radius: 3.5px; background: #34C759;
    }

    // ---- виджеты ----
    HorizontalLayout {
        x: 27px; y: 65px; width: parent.width - 54px;
        spacing: 14px;
        IosWidget { kind: 0; horizontal-stretch: 1; }
        IosWidget { kind: 1; horizontal-stretch: 1; }
    }

    // ---- сетка иконок 4 x 4 ----
    VerticalLayout {
        x: 27px; y: 240px; width: parent.width - 54px;
        spacing: 16px;
'''

TAIL = r'''    }

    // ---- капсула «Поиск» ----
    search := Rectangle {
        x: (parent.width - self.width) / 2;
        y: parent.height - 145px;
        width: 77px;
        height: 33px;
        border-radius: 16.5px;
        background: rgba(255, 255, 255, 0.07);
        border-width: 1px;
        border-color: rgba(255, 255, 255, 0.10);
        Rectangle { x: 10px; y: 12px; width: 7px; height: 7px; border-radius: 3.5px; border-width: 1.4px; border-color: rgba(255, 255, 255, 0.85); }
        Path { commands: "M 16 18 L 20 22"; stroke: rgba(255, 255, 255, 0.85); stroke-width: 1.4px; }
        Text {
            x: 24px; width: 44px; height: 33px;
            text: "Поиск";
            font-family: "Inter"; font-size: 11.5px; font-weight: 600;
            color: rgba(255, 255, 255, 0.92); vertical-alignment: center;
        }
        TouchArea { clicked => { root.open_app(); } }
    }

    // ---- док ----
    Rectangle {
        x: (parent.width - self.width) / 2;
        y: parent.height - 104px;
        width: min(parent.width - 30px, 345px);
        height: 92px;
        border-radius: 46px;
        background: rgba(255, 255, 255, 0.055);
        border-width: 1px;
        border-color: rgba(255, 255, 255, 0.10);
        HorizontalLayout {
            padding: 16px;
            spacing: 20px;
            IosTile { width: 60px; height: 60px; glyph: 0; accent: #0A84FF; label: ""; clicked => { root.open_app(); } }
            IosTile { width: 60px; height: 60px; glyph: 5; accent: #FF453A; label: ""; clicked => { root.open_app(); } }
            IosTile { width: 60px; height: 60px; glyph: 8; accent: #FFD60A; label: ""; clicked => { root.open_app(); } }
            IosTile { width: 60px; height: 60px; glyph: 6; accent: #8E8E93; label: ""; clicked => { root.open_app(); } }
        }
    }

    // ---- индикатор «домой» ----
    Rectangle {
        x: (parent.width - self.width) / 2;
        y: parent.height - 9px;
        width: 134px;
        height: 5px;
        border-radius: 2.5px;
        background: rgba(255, 255, 255, 0.85);
    }

    TouchArea { clicked => { root.open_app(); } }
}
'''


def rows():
    out = []
    for r in range(4):
        out.append("        HorizontalLayout {\n            spacing: 25.5px;\n")
        for label, glyph, accent in TILES[r * 4 : r * 4 + 4]:
            out.append(
                f'            IosTile {{ label: "{label}"; glyph: {glyph}; accent: {accent}; '
                "clicked => { root.open_app(); } }\n"
            )
        out.append("        }\n")
    return "".join(out)


def main():
    path = Path("app/ui/app.slint")
    src = path.read_text(encoding="utf-8")
    start = src.index("component IosGlyph inherits Rectangle")
    end = src.index("export component MainWindow inherits Window")
    block = HEAD + rows() + TAIL + "\n"
    src = src[:start] + block + src[end:]
    path.write_text(src, encoding="utf-8")
    print("блок iOS 27 обновлён")


if __name__ == "__main__":
    main()
