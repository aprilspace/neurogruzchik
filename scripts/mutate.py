#!/usr/bin/env python3
"""Мутационная проверка тестов: ломаем код по одному месту и ждём красный прогон.

Каждая мутация — пара «что заменить» / «на что заменить» в файле репозитория.
Мутация «поймана», если `scripts/dev_test.sh` после неё падает. Файл всегда
восстанавливается, поэтому прогон можно прерывать.

Использование: python3 scripts/mutate.py [номер ...]
Код выхода: 0 — все мутации пойманы, 1 — есть пропущенные.
"""

import os
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

MUTATIONS = [
    # 0.26.0 — ползунок плавности (R8.2)
    ("ползунок не влияет на переходы экранов", 'app/ui/app.slint',
     "property <duration> page_ms: 500ms * root.anim;",
     "property <duration> page_ms: 500ms;"),
    ("плавность не сохраняется в склад", 'app/src/lib.rs',
     "                s.state.board.territory.settings.anim = level;",
     "                let _ = level;"),
    # 0.13.0 — остаток QA 0.12.1
    ("счётчики кнопки перепутаны: у кучи считаем ячейку", 'app/src/lib.rs',
     "    if at.storage == StorageKind::Rack {\n        (open, 0)",
     "    if true {\n        (open, 0)"),
    ("ограничение отсека убрано", 'app/src/lib.rs',
     "        let sec = section.clamp(1, c.bays());", "        let sec = section;"),
    ("ограничение полки убрано", 'app/src/lib.rs',
     "        let lvl = (level as u32).clamp(1, c.shelf_count()) as u8;",
     "        let lvl = level;"),
    ("список ячейки снова по контейнеру, а не по ячейке", 'app/src/lib.rs',
     "        .filter(|r| neurocore::board::same_cell(&r.location, at))",
     "        .filter(|r| r.location.container == at.container)"),
    ("кнопка кучи считается по счётчику стеллажа", 'app/ui/app.slint',
     "if (root.pile_open_count > 0) : MiniBtn { label: \"Забрать всё\";",
     "if (root.cell_open_count > 0) : MiniBtn { label: \"Забрать всё\";"),
    ("«Забрать всё» берёт только первый ролик", 'core/src/board.rs',
     "        ids.iter().filter_map(|id| self.take_roll(id, now)).collect()",
     "        ids.first().into_iter().filter_map(|id| self.take_roll(id, now)).collect()"),

    # 0.14.0 — чтение штрихкода с этикетки
    ("штрихкод не проверяет контрольную сумму", 'core/src/barcode.rs',
     "    if checksum_ok(&digits) {", "    if true {"),
    ("модули EAN-8 считаются со сдвигом", 'core/src/barcode.rs',
     "match_digit(&bits[36 + d * 7..36 + (d + 1) * 7], false)",
     "match_digit(&bits[35 + d * 7..35 + (d + 1) * 7], false)"),
    ("допуск на шум убран: один пиксель ломает цифру", 'core/src/barcode.rs',
     "            if dist <= 1 && best.is_none_or(|(_, _, d)| dist < d) {",
     "            if dist == 0 && best.is_none_or(|(_, _, d)| dist < d) {"),
    ("перевёрнутая этикетка не читается", 'core/src/barcode.rs',
     "    if let Some(b) = decode_row_forward(row) {\n        return Some(b);\n    }",
     "    if let Some(b) = decode_row_forward(row) {\n        return Some(b);\n    }\n    if true { return None; }"),
    ("партия с пробелами не находится по коду", 'core/src/barcode.rs',
     "        .filter(|r| norm(&r.batch) == want || norm(&r.id) == want)",
     "        .filter(|r| r.batch == want || r.id == want)"),
    ("серый считается по одному каналу", 'app/src/barcode_scan.rs',
     "        .map(|p| ((p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114) / 1000) as u8)",
     "        .map(|p| p[0])"),
    ("один код показывается каждый кадр", 'app/src/barcode_scan.rs',
     "                if last.as_deref() == Some(code) {\n                    return false;\n                }",
     "                if false {\n                    return false;\n                }"),

    # 0.12.2 — срочные правки по жалобам владельца
    ("страница браузеру не отдаётся", 'app/src/google_ocr.rs',
     "    let _ = stream.write_all(resp.as_bytes());", "    let _ = resp.len();"),
    ("служебный запрос принят за ответ Google", 'app/src/google_ocr.rs',
     "    if !has_redirect_params(&query) {", "    if false {"),
    ("после кода приложение не возвращается", 'app/src/google_ocr.rs',
     "                crate::android_glue::bring_to_front();\n", ""),
    ("порт возврата снова случайный", 'app/src/google_ocr.rs',
     '    TcpListener::bind(("127.0.0.1", LOOPBACK_PORT))\n        .or_else(|_| TcpListener::bind("127.0.0.1:0"))',
     '    TcpListener::bind("127.0.0.1:0")'),
    ("кадры камеры не занимают слот облака", 'app/src/cloud_ocr.rs',
     "    begin_auto_with(auto_due())", "    begin_auto_with(false)"),
    ("экран сканера снова в общей прокрутке", 'app/ui/app.slint',
     "if (root.screen != 12 && root.screen != 14) : ScrollView {",
     "if (root.screen != 14) : ScrollView {"),
    ("значок снова мелкий: глиф не заполняет сквиркл", 'glass/src/icon.rs',
     'glyph(canvas, size / 2.0, size / 2.0, size * 0.86, false);',
     'glyph(canvas, size / 2.0, size / 2.0, size * 0.40, false);'),
    ("у роликов пропала втулка: торец стал сплошным", 'glass/src/tile.rs',
     'canvas.draw_circle(Point::new(cx, cy), 1.9, &void);',
     'canvas.draw_circle(Point::new(cx, cy), 0.0, &void);'),
    ("стекло снова синеет на тёмном фоне", 'glass/src/lib.rs',
     'let sat = 0.45 + 0.55 * luma;', 'let sat = 1.0;'),
    ("плавные анимации выключены по умолчанию", 'core/src/model.rs',
     'fn default_smooth() -> bool {\n    // Включено: без анимаций смена экрана выглядит рывком (§23.11).\n    true\n}',
     'fn default_smooth() -> bool {\n    false\n}'),
    ("капсула снова уходит без анимации", 'app/ui/app.slint',
     'animate opacity, y { duration: root.dock_ms; easing: ease-out; }',
     'animate opacity, y { duration: 1ms; easing: ease-out; }'),
]


def run_tests():
    r = subprocess.run(["bash", os.path.join(ROOT, "scripts", "dev_test.sh")],
                       cwd=ROOT, capture_output=True, text=True)
    return r.returncode == 0


def main(argv):
    picked = {int(a) for a in argv}
    caught = 0
    missed = []
    for i, (name, rel, old, new) in enumerate(MUTATIONS, 1):
        if picked and i not in picked:
            continue
        path = os.path.join(ROOT, rel)
        with open(path, encoding='utf-8') as f:
            src = f.read()
        if old not in src:
            print(f'{i:2}. НЕ НАЙДЕНО: {name} ({rel})', flush=True)
            missed.append(name)
            continue
        with open(path, 'w', encoding='utf-8') as f:
            f.write(src.replace(old, new, 1))
        try:
            green = run_tests()
        finally:
            with open(path, 'w', encoding='utf-8') as f:
                f.write(src)
            os.utime(path, None)
        if green:
            print(f'{i:2}. ПРОПУЩЕНА: {name}', flush=True)
            missed.append(name)
        else:
            caught += 1
            print(f'{i:2}. поймана: {name}', flush=True)
    total = len(picked) if picked else len(MUTATIONS)
    print(f'итог: {caught}/{total}')
    return 0 if not missed else 1


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
