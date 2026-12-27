"""Распаковать один файл из zip-архива: python3 unzip_member.py <архив> <имя> <куда>."""

import shutil
import sys
import zipfile

archive, member, dest = sys.argv[1:4]
with zipfile.ZipFile(archive) as z, z.open(member) as src, open(dest, "wb") as out:
    shutil.copyfileobj(src, out)
