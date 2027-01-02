"""Проверка стража склейки: три случая, каждый в своём временном репозитории.

Страж нужен потому, что прежняя версия в `release_now.sh` смотрела только на
незакоммиченные правки: обычный порядок «правка → замер → коммит → релиз» проходил мимо
неё, и релиз без склейки был возможен.
"""
import os
import subprocess
import tempfile
from pathlib import Path

GUARD = Path(__file__).resolve().parent / "collage_guard.sh"
COLLAGE = "docs/screens/preview/dock-compare.png"


def git(repo: Path, *args: str, when: str = "") -> None:
    env = dict(os.environ)
    if when:
        env["GIT_AUTHOR_DATE"] = env["GIT_COMMITTER_DATE"] = when
    subprocess.run(["git", *args], cwd=repo, check=True, capture_output=True, env=env)


def make_repo(tmp: Path, order: str) -> Path:
    """order: 'ui_first' — интерфейс закоммичен раньше склейки, 'together' — одним коммитом."""
    repo = tmp / "r"
    repo.mkdir(parents=True)
    git(repo, "init", "-q")
    git(repo, "config", "user.email", "t@t")
    git(repo, "config", "user.name", "t")
    (repo / "glass").mkdir()
    (repo / "docs/screens/preview").mkdir(parents=True)
    (repo / "glass/lib.rs").write_text("// v1\n")
    (repo / COLLAGE).write_bytes(b"png")
    if order == "ui_first":
        # склейка снята раньше правки интерфейса — страж обязан отказать
        git(repo, "add", COLLAGE)
        git(repo, "commit", "-qm", "склейка", when="2020-01-01T00:00:00")
        git(repo, "add", "glass")
        git(repo, "commit", "-qm", "правка интерфейса", when="2021-01-01T00:00:00")
    else:
        git(repo, "add", "-A")
        git(repo, "commit", "-qm", "правка и склейка вместе")
    return repo


def guard(repo: Path, skip: bool = False) -> int:
    env = {"NG_SKIP_COLLAGE": "1"} if skip else {}
    return subprocess.run(
        ["bash", str(GUARD), str(repo)],
        capture_output=True,
        env={**os.environ, **env},
    ).returncode


def main() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        t = Path(tmp)
        # 1. склейка старше правки интерфейса — отказ
        repo = make_repo(t / "a", "ui_first")
        code = guard(repo)
        assert code == 1, f"склейка старше правки: ждали 1, получили {code}"

        # 2. правка и склейка одним коммитом — проход
        repo = make_repo(t / "b", "together")
        code = guard(repo)
        assert code == 0, f"правка со склейкой вместе: ждали 0, получили {code}"

        # 3. незакоммиченная правка интерфейса — отказ
        (repo / "glass/lib.rs").write_text("// v3\n")
        code = guard(repo)
        assert code == 1, f"незакоммиченная правка: ждали 1, получили {code}"

        # 4. обход NG_SKIP_COLLAGE=1 — проход
        code = guard(repo, skip=True)
        assert code == 0, f"обход: ждали 0, получили {code}"
    print("страж склейки: 4/4")


if __name__ == "__main__":
    main()
