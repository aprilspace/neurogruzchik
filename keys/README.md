# Закрытые данные сборки

Репозиторий публичный, поэтому здесь лежит только шифрованный архив. Пароль в
репозиторий не попадает: он у владельца в менеджере паролей.

## Что внутри

`neurogruzchik-secrets.tar.gz.enc` — архив `tar.gz`, зашифрованный AES-256-CBC
(PBKDF2, 200 000 итераций). Внутри:

| Файл | Что это |
|---|---|
| `release.keystore` | постоянный ключ подписи APK, `CN=NeuroGruzchik Release` |
| `keystore-pass.txt` | пароль хранилища и ключа |
| `oauth.json` | OAuth-клиенты Google: Desktop (client ID + secret) и Android (client ID) |

`oauth.json` содержит также отпечатки подписи: SHA-1
`57236404b43d22f82a9c7ffddee98d332bd4f7de`, SHA-256
`d07cb5e5c4f389c48299f84dd1ff317eb840dd233bf47923701e1ef10ccbac27`, MD5
`d6420067e07b8a494942741d0221d48c`.

## Как расшифровать

```bash
openssl enc -d -aes-256-cbc -pbkdf2 -iter 200000 \
  -in keys/neurogruzchik-secrets.tar.gz.enc \
  -out /tmp/neurogruzchik-secrets.tar.gz
mkdir -p /tmp/neurogruzchik-secrets
tar -xzf /tmp/neurogruzchik-secrets.tar.gz -C /tmp/neurogruzchik-secrets
rm -f /tmp/neurogruzchik-secrets.tar.gz
```

Дальше ключ подписи подставляется в сборку:

```bash
ANDROID_KEYSTORE_PATH=/tmp/neurogruzchik-secrets/release.keystore \
ANDROID_KEYSTORE_PASSWORD="$(cat /tmp/neurogruzchik-secrets/keystore-pass.txt)" \
bash scripts/local_apk.sh
```

Ключи Google вшиваются в APK при сборке и в репозиторий не попадают:

```bash
GOOGLE_CLIENT_ID=... GOOGLE_CLIENT_SECRET=... GOOGLE_ANDROID_CLIENT_ID=... \
ANDROID_KEYSTORE_PATH=... ANDROID_KEYSTORE_PASSWORD=... bash scripts/local_apk.sh
```

## Правила

1. Ключ подписи не меняется никогда. SHA-1 этого ключа зарегистрирован в OAuth-клиенте
   Google типа Android; другой ключ даёт другой SHA-1, и вход через аккаунт телефона
   перестаёт работать. Обновление поверх установленного приложения с другим ключом
   Android тоже не поставит.
2. Пароль архива и пароль хранилища не коммитятся, не публикуются и не пересылаются в
   открытых каналах.
3. Архив пересоздаётся только при добавлении новых закрытых данных; старый архив при
   этом заменяется, а не дополняется.
