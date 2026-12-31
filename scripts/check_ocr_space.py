#!/usr/bin/env python3
"""Живая проверка облачного распознавания без Google (OCR.space).

Рисует картинку с текстом этикетки, отправляет её тем же запросом, что и
приложение (apikey, language=rus, OCREngine=2), и печатает распознанное.
Код возврата 0 — облако ответило и текст найден, 1 — иначе.

    python3 scripts/check_ocr_space.py [--key helloworld]
"""

import argparse
import json
import struct
import sys
import urllib.request
import zlib

ENDPOINT = 'https://api.ocr.space/parse/image'

FONT = {
    ' ': ['00000'] * 7,
    '0': ['01110', '10001', '10011', '10101', '11001', '10001', '01110'],
    '1': ['00100', '01100', '00100', '00100', '00100', '00100', '01110'],
    '2': ['01110', '10001', '00001', '00110', '01000', '10000', '11111'],
    '3': ['11110', '00001', '00001', '01110', '00001', '00001', '11110'],
    '4': ['00010', '00110', '01010', '10010', '11111', '00010', '00010'],
    '5': ['11111', '10000', '11110', '00001', '00001', '10001', '01110'],
    '6': ['00110', '01000', '10000', '11110', '10001', '10001', '01110'],
    '7': ['11111', '00001', '00010', '00100', '01000', '01000', '01000'],
    '8': ['01110', '10001', '10001', '01110', '10001', '10001', '01110'],
    '9': ['01110', '10001', '10001', '01111', '00001', '00010', '01100'],
    'A': ['01110', '10001', '10001', '11111', '10001', '10001', '10001'],
    'C': ['01110', '10001', '10000', '10000', '10000', '10001', '01110'],
    'E': ['11111', '10000', '10000', '11110', '10000', '10000', '11111'],
    'I': ['01110', '00100', '00100', '00100', '00100', '00100', '01110'],
    'L': ['10000', '10000', '10000', '10000', '10000', '10000', '11111'],
    'O': ['01110', '10001', '10001', '10001', '10001', '10001', '01110'],
    'R': ['11110', '10001', '10001', '11110', '10100', '10010', '10001'],
    'T': ['11111', '00100', '00100', '00100', '00100', '00100', '00100'],
}


def render_png(lines, scale=6, margin=24):
    """PNG с чёрным текстом на белом фоне: свой шрифт 5x7, без внешних библиотек."""
    char_w, char_h, gap = 5, 7, 1
    width = max(len(t) for t in lines) * (char_w + gap) * scale + margin * 2
    height = len(lines) * (char_h + 2) * scale + margin * 2
    px = bytearray(b'\xff' * (width * height * 3))
    for row, text in enumerate(lines):
        y0 = margin + row * (char_h + 2) * scale
        for col, ch in enumerate(text.upper()):
            pattern = FONT.get(ch, FONT[' '])
            x0 = margin + col * (char_w + gap) * scale
            for gy, bits in enumerate(pattern):
                for gx, bit in enumerate(bits):
                    if bit != '1':
                        continue
                    for dy in range(scale):
                        for dx in range(scale):
                            x = x0 + gx * scale + dx
                            y = y0 + gy * scale + dy
                            if x < width and y < height:
                                i = (y * width + x) * 3
                                px[i:i + 3] = b'\x00\x00\x00'
    raw = b''.join(b'\x00' + bytes(px[y * width * 3:(y + 1) * width * 3]) for y in range(height))
    def chunk(tag, data):
        body = tag + data
        return struct.pack('>I', len(data)) + body + struct.pack('>I', zlib.crc32(body) & 0xFFFFFFFF)
    return (b'\x89PNG\r\n\x1a\n'
            + chunk(b'IHDR', struct.pack('>IIBBBBB', width, height, 8, 2, 0, 0, 0))
            + chunk(b'IDAT', zlib.compress(raw, 9))
            + chunk(b'IEND', b''))


def post(key, png):
    boundary = '----neurogruzchik-check'
    body = bytearray()
    for name, value in (('apikey', key), ('language', 'rus'), ('isOverlayRequired', 'false'),
                        ('scale', 'true'), ('OCREngine', '2')):
        body += f'--{boundary}\r\nContent-Disposition: form-data; name="{name}"\r\n\r\n{value}\r\n'.encode()
    body += (f'--{boundary}\r\nContent-Disposition: form-data; name="file"; '
             f'filename="label.png"\r\nContent-Type: image/png\r\n\r\n').encode()
    body += png
    body += f'\r\n--{boundary}--\r\n'.encode()
    req = urllib.request.Request(
        ENDPOINT, data=bytes(body), method='POST',
        headers={'Content-Type': f'multipart/form-data; boundary={boundary}'},
    )
    with urllib.request.urlopen(req, timeout=60) as resp:
        return json.loads(resp.read().decode('utf-8'))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--key', default='helloworld')
    args = ap.parse_args()
    lines = ['ROLL 12345', 'ART 67890']
    png = render_png(lines)
    print(f'картинка: {len(png)} байт, строки: {lines}')
    try:
        answer = post(args.key, png)
    except Exception as e:  # сеть, таймаут, 4xx/5xx
        print(f'ОТКАЗ: облако недоступно: {e}')
        return 1
    if answer.get('IsErroredOnProcessing'):
        print(f'ОТКАЗ: облако вернуло ошибку: {answer.get("ErrorMessage")}')
        return 1
    text = ''.join((r.get('ParsedText') or '') for r in answer.get('ParsedResults') or [])
    print(f'распознано: {text.strip()!r}')
    digits = sum(c.isdigit() for c in text)
    ok = 'ROLL' in text.upper() and digits >= 5
    print('OK: облако без Google работает' if ok else 'ОТКАЗ: текст этикетки не распознан')
    return 0 if ok else 1


if __name__ == '__main__':
    sys.exit(main())
